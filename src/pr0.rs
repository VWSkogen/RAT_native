//! Reader and writer for the Windows program's .pr0 profile files.
//!
//! The format is nested brackets: `[tag=value attr=value [child] ...]`.
use crate::model::{new_guid, Action, Command, Mouse, Profile, Source};
use crate::settings::Settings;

const SHIFT_ID: &str = "13C71966-F0AA-471c-B684-A1A17F51DA73";
/// Ids of the pointer (its x axis has the same, the y axis the next) and the scroll wheel.
const POINTER: u32 = 0x10030;
const WHEEL: u32 = 0x10038;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub tag: String,
    /// In file order. The node's own value is the attribute named like the tag.
    pub attrs: Vec<(String, Value)>,
    pub children: Vec<Node>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Blob(String),
}

impl Node {
    pub fn new(tag: &str, attrs: &[(&str, &str)]) -> Self {
        Self {
            tag: tag.into(),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), Value::Text(v.to_string()))).collect(),
            children: vec![],
        }
    }
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find_map(|(n, v)| match v {
            Value::Text(t) if n == k => Some(t.as_str()),
            _ => None,
        })
    }
    pub fn set(&mut self, k: &str, v: &str) {
        let v = Value::Text(v.into());
        match self.attrs.iter_mut().find(|(n, _)| n == k) {
            Some(a) => a.1 = v,
            None => self.attrs.push((k.into(), v)),
        }
    }
    fn number(&self, k: &str) -> Option<u32> {
        parse_number(self.attr(k)?)
    }
    pub fn find(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find_map(|c| if c.tag == tag { Some(c) } else { c.find(tag) })
    }
    fn find_mut(&mut self, tag: &str) -> Option<&mut Node> {
        for c in &mut self.children {
            if c.tag == tag {
                return Some(c);
            }
            if let Some(n) = c.find_mut(tag) {
                return Some(n);
            }
        }
        None
    }
    fn child(&mut self, tag: &str) -> &mut Node {
        let i = self.children.iter().position(|c| c.tag == tag).unwrap_or_else(|| {
            self.children.push(Node::new(tag, &[]));
            self.children.len() - 1
        });
        &mut self.children[i]
    }
}

fn parse_number(s: &str) -> Option<u32> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse::<i64>().ok().map(|v| v as u32),
    }
}

/// Accepts UTF-16 (either order, with BOM) and UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        let u: Vec<u16> = bytes[2..].as_chunks().0.iter().map(|c| f(*c)).collect();
        String::from_utf16_lossy(&u)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into(),
        _ => String::from_utf8_lossy(bytes).into(),
    }
}
pub fn encode_text(s: &str) -> Vec<u8> {
    [0xFF, 0xFE].into_iter().chain(s.encode_utf16().flat_map(|u| u.to_le_bytes())).collect()
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: usize,
}
type PResult<T> = Result<T, String>;

impl Parser {
    fn err<T>(&self, m: &str) -> PResult<T> {
        let line = 1 + self.s[..self.i.min(self.s.len())].iter().filter(|c| **c == '\n').count();
        Err(format!("line {line}: {m}"))
    }
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn space(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace() || c == '\0') {
            self.i += 1;
        }
    }
    fn word(&mut self) -> String {
        let from = self.i;
        while self.peek().is_some_and(|c| !c.is_whitespace() && !"[]=<".contains(c)) {
            self.i += 1;
        }
        self.s[from..self.i].iter().collect()
    }
    fn value(&mut self) -> PResult<String> {
        if self.peek() != Some('\'') {
            let from = self.i;
            while self.peek().is_some_and(|c| !c.is_whitespace() && !"[]".contains(c)) {
                self.i += 1;
            }
            return Ok(self.s[from..self.i].iter().collect());
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return self.err("text is missing its closing quote"),
                Some('\'') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some('\\') if self.s.get(self.i + 1) == Some(&'\'') => {
                    out.push('\'');
                    self.i += 2;
                }
                // Only a run of backslashes that ends the text is doubled.
                Some('\\') if self.s.get(self.i + 1) == Some(&'\\') && self.s.get(self.i + 2) == Some(&'\'') => {
                    out.push('\\');
                    self.i += 2;
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }
    fn node(&mut self) -> PResult<Node> {
        if self.depth > 64 {
            return self.err("nested too deeply");
        }
        self.i += 1; // '['
        self.space();
        let tag = self.word();
        if tag.is_empty() {
            return self.err("a tag name is missing after '['");
        }
        let mut n = Node { tag: tag.clone(), ..Default::default() };
        let mut key = tag;
        loop {
            match self.peek() {
                Some('=') => {
                    self.i += 1;
                    let v = self.value()?;
                    n.attrs.push((std::mem::take(&mut key), Value::Text(v)));
                }
                Some('<') => {
                    let Some(len) = self.s[self.i..].iter().position(|c| *c == '>') else {
                        return self.err("binary data is missing '>'");
                    };
                    let raw = self.s[self.i + 1..self.i + len].iter().collect();
                    n.attrs.push((std::mem::take(&mut key), Value::Blob(raw)));
                    self.i += len + 1;
                }
                _ => {}
            }
            self.space();
            match self.peek() {
                None => return self.err("the file ends before the last ']'"),
                Some(']') => {
                    self.i += 1;
                    return Ok(n);
                }
                Some('[') => {
                    self.depth += 1;
                    n.children.push(self.node()?);
                    self.depth -= 1;
                }
                Some(_) => {
                    key = self.word();
                    if key.is_empty() {
                        return self.err("unexpected character");
                    }
                }
            }
        }
    }
}

pub fn parse(text: &str) -> PResult<Node> {
    let mut p = Parser { s: text.chars().collect(), i: 0, depth: 0 };
    p.space();
    if p.peek() != Some('[') {
        return p.err("this is not a profile file");
    }
    p.node()
}

fn quote(v: &str) -> String {
    if !v.is_empty() && !v.contains([' ', '\t', '\r', '\n', '[', ']', '=', '\'', '<']) {
        return v.into();
    }
    let mut s = v.replace('\'', "\\'");
    if v.ends_with('\\') {
        s.push('\\');
    }
    format!("'{s}'")
}

fn write_node(n: &Node, depth: usize, out: &mut String) {
    if depth > 0 {
        out.push_str("\r\n");
        out.push_str(&"  ".repeat(depth));
    }
    out.push('[');
    out.push_str(&n.tag);
    let own = n.attrs.iter().position(|(k, _)| *k == n.tag);
    let order = own.into_iter().chain((0..n.attrs.len()).filter(|i| Some(*i) != own));
    for i in order {
        let (k, v) = &n.attrs[i];
        if Some(i) != own {
            out.push(' ');
            out.push_str(k);
        }
        match v {
            Value::Text(t) => {
                out.push('=');
                out.push_str(&quote(t));
            }
            Value::Blob(b) => {
                out.push('<');
                out.push_str(b);
                out.push('>');
            }
        }
    }
    for c in &n.children {
        write_node(c, depth + 1, out);
    }
    out.push(']');
}
pub fn write(n: &Node) -> String {
    let mut s = String::new();
    write_node(n, 0, &mut s);
    s
}

fn action_from(n: &Node) -> Option<Action> {
    let source = match n.attr("device")? {
        "keyboard" => Source::Keyboard,
        "mouse" => Source::Mouse,
        "hotkey" | "consumer" => Source::Consumer,
        _ => return None,
    };
    let (page, mut usage) = (n.number("page")? as u16, n.number("usage")? as u16);
    if source == Source::Consumer && page == 12 && usage == 406 {
        usage = 547; // The original substitutes "browser home" for this one.
    }
    Some(Action { source, page, usage, value: n.number("value")? as u8, time: n.number("time").unwrap_or(0).min(65535) as u16 })
}
fn action_node(a: &Action) -> Node {
    let device = match a.source { Source::Keyboard => "keyboard", Source::Mouse => "mouse", Source::Consumer => "hotkey" };
    // Wheel-down is stored as a signed -1.
    let value = if a.page == 1 { a.value as i8 as i32 as u32 } else { a.value as u32 };
    let hex = |v: u32| format!("0x{v:08X}");
    Node::new("action", &[("device", device), ("time", &hex(a.time.into())), ("usage", &hex(a.usage.into())), ("page", &hex(a.page.into())), ("value", &hex(value))])
}

fn command_from(n: &Node) -> Option<Command> {
    let mut c = Command { id: n.attr("actioncommand")?.into(), name: n.attr("name").unwrap_or("Command").into(), playback: n.attr("playback").is_some_and(|v| v.eq_ignore_ascii_case("true")), ..Default::default() };
    c.extra = n.attrs.iter().filter_map(|(k, v)| match v {
        Value::Text(t) if !["actioncommand", "name", "playback"].contains(&k.as_str()) => Some((k.clone(), t.clone())),
        _ => None,
    }).collect();
    for b in n.children.iter().filter(|b| b.tag == "actionblock") {
        let actions = b.children.iter().filter(|a| a.tag == "action").filter_map(action_from);
        match b.attr("type") {
            Some("repeat") => c.repeat.extend(actions),
            Some("release") => c.release.extend(actions),
            _ => c.press.extend(actions),
        }
    }
    Some(c)
}
fn command_node(c: &Command) -> Node {
    let mut n = Node::new("actioncommand", &[("actioncommand", &c.id), ("name", &c.name)]);
    for (k, v) in &c.extra {
        n.set(k, v);
    }
    if c.playback {
        n.set("playback", "true");
    }
    let simple = c.repeat.is_empty() && c.release.is_empty() && c.press.iter().all(|a| a.time == 0);
    for (kind, actions) in [("press", &c.press), ("repeat", &c.repeat), ("release", &c.release)] {
        if actions.is_empty() {
            continue;
        }
        let mut b = Node::new("actionblock", &[("actionblock", if simple { "regular" } else { "macro" })]);
        if kind != "press" {
            b.set("type", kind);
        }
        b.children = actions.iter().map(action_node).collect();
        n.children.push(b);
    }
    n
}

/// A profile file without commands. It lists the mouse's controls, as the Windows program expects.
fn empty_file(mouse: Mouse) -> Node {
    let spec = mouse.spec();
    let hex = |v: u32| format!("0x{v:08X}");
    let with = |mut n: Node, children: Vec<Node>| {
        n.children = children;
        n
    };
    let control = |tag: &str, id: u32, name: &str| Node::new(tag, &[(tag, &hex(id)), ("name", name)]);
    let pointer = |axes: Vec<Node>| with(control("mousepointer", POINTER, "Cursor"), axes);
    let axes = || vec![control("mouseaxis", POINTER, "X Axis"), control("mouseaxis", POINTER + 1, "Y Axis")];

    let mut buttons: Vec<_> = spec.buttons.iter().filter(|b| b.wheel.is_none()).collect();
    buttons.sort_by_key(|b| b.control);
    // The file format has a three-way mode switch after the last button. These mice do not have one.
    let mode = buttons.last().map_or(0, |b| b.control + 1);
    let modes = (0..3).map(|i| {
        let mut n = control("button", mode + i, &format!("Mode {}", i + 1));
        n.set("latchable", "false");
        n
    }).collect();
    let mut controls = vec![pointer(axes()), control("mouseaxis", WHEEL, "Scroll Wheel")];
    controls.extend(buttons.iter().map(|b| control("button", b.control, b.name)));
    controls.push(with(control("slider", mode, "Mode"), modes));

    let speed = axes().into_iter().map(|mut a| {
        a.set("envelope", "sensitivity");
        with(a, vec![Node::new("sensitivity", &[("sensitivity", "0x0000001D")])])
    }).collect();
    let shift = with(Node::new("shift", &[("shift", SHIFT_ID), ("name", "Unshifted")]), vec![with(Node::new("assignments", &[]), vec![pointer(speed)])]);
    let member = Node::new("member", &[("member", spec.member), ("name", &format!("Mad Catz {}", spec.name)), ("shortname", spec.xml_root)]);
    let controller = with(
        Node::new("controller", &[("controller", spec.controller), ("group", "Mice")]),
        vec![member, with(Node::new("controls", &[]), controls), with(Node::new("shifts", &[]), vec![shift])],
    );
    with(Node::new("profile", &[("profile", "Default"), ("version", "0x00000003")]), vec![with(Node::new("controllers", &[]), vec![controller])])
}

fn control_of(n: &Node) -> Option<u32> {
    n.number(&n.tag)
}

impl Profile {
    pub fn new(mouse: Mouse, name: &str) -> Self {
        Self { mouse, name: name.into(), commands: vec![], assignments: vec![None; mouse.buttons().len()], settings: Settings::new(mouse), base: empty_file(mouse) }
    }

    /// The mouse a profile file was made for. Files that do not say are taken as DWS files.
    pub fn mouse_of(root: &Node) -> Mouse {
        let id = root.find("member").and_then(|n| n.attr("member"));
        Mouse::ALL.into_iter().find(|m| id.is_some_and(|i| i.eq_ignore_ascii_case(m.spec().member))).unwrap_or(Mouse::Dws)
    }

    pub fn from_node(root: Node, mouse: Mouse, settings: Settings) -> PResult<Self> {
        if root.tag != "profile" {
            return Err("this is not a profile file".into());
        }
        let commands: Vec<Command> = root.find("commands").map_or(vec![], |n| n.children.iter().filter_map(command_from).collect());
        let mut assignments = vec![None; mouse.buttons().len()];
        for n in root.find("assignments").map_or(&[][..], |n| &n.children) {
            for (i, b) in mouse.buttons().iter().enumerate().filter(|(_, b)| control_of(n) == Some(b.control)) {
                assignments[i] = match b.wheel {
                    None => n.find("band").and_then(|x| x.attr("command")),
                    Some(up) => n.find("directional").and_then(|x| x.attr(if up { "increment" } else { "decrement" })),
                }
                .filter(|id| commands.iter().any(|c| c.id.eq_ignore_ascii_case(id)))
                .map(Into::into);
            }
        }
        Ok(Self { mouse, name: root.attr("profile").unwrap_or("Profile").into(), commands, assignments, settings, base: root })
    }

    pub fn to_node(&self) -> Node {
        let mut root = self.base.clone();
        root.set("profile", &self.name);
        root.set("version", "0x00000005");
        if root.find("commands").is_none() {
            root.children.push(Node::new("commands", &[]));
        }
        root.find_mut("commands").unwrap().children = self.commands.iter().map(command_node).collect();
        if root.find("assignments").is_none() {
            let shifts = match root.find_mut("controller") {
                Some(c) => c.child("shifts"),
                None => root.child("shifts"),
            };
            let shift = shifts.child("shift");
            shift.set("shift", SHIFT_ID);
            shift.child("assignments");
        }
        let list = &mut root.find_mut("assignments").unwrap().children;
        let buttons = self.mouse.buttons();
        list.retain(|n| !buttons.iter().any(|b| control_of(n) == Some(b.control)));
        for (i, b) in buttons.iter().enumerate() {
            let (Some(id), None) = (&self.assignments[i], b.wheel) else { continue };
            let mut n = Node::new("button", &[("button", &format!("0x{:08X}", b.control)), ("role", "bands")]);
            n.child("bands").children.push(Node::new("band", &[("band", "1"), ("command", id)]));
            list.push(n);
        }
        let wheel: Vec<_> = buttons.iter().zip(&self.assignments).filter_map(|(b, a)| Some((b.wheel?, a.as_ref()?))).collect();
        if !wheel.is_empty() {
            let mut n = Node::new("mouseaxis", &[("mouseaxis", "0x00010038"), ("role", "directional")]);
            for (up, id) in wheel {
                n.child("directional").set(if up { "increment" } else { "decrement" }, id);
            }
            list.push(n);
        }
        root
    }

    pub fn new_command(name: &str, press: Vec<Action>) -> Command {
        Command { id: new_guid(), name: name.into(), press, ..Default::default() }
    }
}
