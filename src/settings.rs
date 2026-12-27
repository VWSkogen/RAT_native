//! Sensor settings, stored in an .xml file next to each .pr0 file.
use crate::model::Mouse;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dpi {
    pub x: u16,
    pub y: u16,
    pub linked: bool,
}
impl Dpi {
    pub const fn both(v: u16) -> Self {
        Self { x: v, y: v, linked: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    DpiCycle,
    DpiUp,
    DpiDown,
    PrecisionAim,
}
impl Feature {
    pub const ALL: [Feature; 4] = [Feature::DpiCycle, Feature::DpiUp, Feature::DpiDown, Feature::PrecisionAim];
    pub fn code(self) -> u8 {
        match self { Feature::DpiCycle => 11, Feature::DpiUp => 9, Feature::DpiDown => 10, Feature::PrecisionAim => 16 }
    }
    pub fn label(self) -> &'static str {
        match self { Feature::DpiCycle => "DPI cycle", Feature::DpiUp => "DPI up", Feature::DpiDown => "DPI down", Feature::PrecisionAim => "Precision aim" }
    }
    fn xml_id(self) -> &'static str {
        match self { Feature::DpiCycle => "DPICycle", Feature::DpiUp => "DPIUp", Feature::DpiDown => "DPIDown", Feature::PrecisionAim => "PrecisionAim" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Steady,
    Breathing,
    Rainbow,
    ColourCycle,
    ColourChase,
}
impl Effect {
    pub const ALL: [Effect; 5] = [Effect::Steady, Effect::Breathing, Effect::Rainbow, Effect::ColourCycle, Effect::ColourChase];
    pub fn label(self) -> &'static str {
        match self { Effect::Steady => "No effect", Effect::Breathing => "Breathing", Effect::Rainbow => "Rainbow", Effect::ColourCycle => "Colour cycle", Effect::ColourChase => "Colour chase" }
    }
    fn xml_id(self) -> &'static str {
        match self { Effect::Steady => "None", Effect::Breathing => "Breathing", Effect::Rainbow => "Rainbow", Effect::ColourCycle => "ColourCycle", Effect::ColourChase => "ColourChase" }
    }
}

/// Lighting of the R.A.T. 6+ and 8+.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lighting {
    pub effect: Effect,
    /// Length of one round of the effect, in milliseconds.
    pub speed: u16,
    pub brightness: u8,
    pub zones: [[u8; 3]; 3],
}
impl Default for Lighting {
    fn default() -> Self {
        Self { effect: Effect::Breathing, speed: 4000, brightness: 255, zones: [[255, 0, 0]; 3] }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub dpi: [Dpi; 4],
    pub precision: Dpi,
    pub poll_rate: u16,
    pub angle_snap: bool,
    features: [Option<u8>; 4],
    /// Only used by mice that have lighting.
    pub lighting: Lighting,
    /// Kept for the original's files; it is never sent to the mouse.
    pub dpi_multiply: String,
}

impl Settings {
    pub fn new(mouse: Mouse) -> Self {
        Self {
            dpi: [800, 1600, 3200, mouse.spec().dpi_max].map(Dpi::both),
            precision: Dpi::both(400),
            poll_rate: 1000,
            angle_snap: false,
            features: Feature::ALL.map(|f| mouse.home(f).map(|b| b as u8)),
            lighting: Lighting::default(),
            dpi_multiply: "1".into(),
        }
    }
}

impl Settings {
    pub fn feature(&self, f: Feature) -> Option<usize> {
        self.features[f as usize].map(Into::into)
    }
    pub fn set_feature(&mut self, f: Feature, button: Option<usize>) {
        self.features[f as usize] = button.map(|b| b as u8);
    }

    pub fn from_xml(text: &str, mouse: Mouse) -> Result<Self, String> {
        let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
        let mut s = Self::new(mouse);
        let spec = mouse.spec();
        let value = |tag: &str| doc.descendants().find(|n| n.has_tag_name(tag))?.attribute("Value");
        let dpis = |tag: &str, max: u16| -> Vec<Dpi> {
            let Some(p) = doc.descendants().find(|n| n.has_tag_name(tag)) else { return vec![] };
            let axis = |n: &roxmltree::Node, k| Some((n.attribute(k)?.parse::<u32>().ok()?.clamp(spec.dpi_min.into(), max.into())) as u16 / spec.dpi_step * spec.dpi_step);
            p.children()
                .filter(|n| n.has_tag_name("Dpi"))
                .filter_map(|n| Some(Dpi { x: axis(&n, "X")?, y: axis(&n, "Y")?, linked: n.attribute("Linked").is_none_or(|v| v.eq_ignore_ascii_case("true")) }))
                .collect()
        };
        for (d, v) in s.dpi.iter_mut().zip(dpis("DpiValues", spec.dpi_max)) {
            *d = v;
        }
        if let Some(v) = dpis("PrecisionAim", spec.precision_max).first() {
            s.precision = *v;
        }
        if let Some(v) = value("AngleSnap") {
            s.angle_snap = v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = value("PollRate").and_then(|v| v.trim_start_matches('_').parse().ok()).filter(|v| spec.poll_rates.contains(v)) {
            s.poll_rate = v;
        }
        if let Some(v) = value("DpiMultiply") {
            s.dpi_multiply = v.into();
        }
        if doc.descendants().any(|n| n.has_tag_name("FeatureMapping")) {
            s.features = [None; 4]; // Files list only the features that are assigned.
        }
        for n in doc.descendants().filter(|n| n.has_tag_name("Feature")) {
            if let Some(f) = Feature::ALL.into_iter().find(|f| n.attribute("Id") == Some(f.xml_id())) {
                let id: Option<u8> = n.attribute("Assignment").and_then(|a| a.parse().ok());
                s.set_feature(f, spec.buttons.iter().position(|b| Some(b.xml) == id));
            }
        }
        if let Some(n) = doc.descendants().find(|n| n.has_tag_name("LedEffect")) {
            let num = |k| n.attribute(k)?.parse::<u16>().ok();
            let l = &mut s.lighting;
            if let Some(e) = Effect::ALL.into_iter().find(|e| n.attribute("EffectType") == Some(e.xml_id())) {
                l.effect = e;
            }
            l.speed = num("Duration").unwrap_or(l.speed);
            l.brightness = num("Brightness").map_or(l.brightness, |v| v.min(255) as u8);
        }
        for (z, n) in s.lighting.zones.iter_mut().zip(doc.descendants().filter(|n| n.has_tag_name("LedColourZone"))) {
            *z = ["Red", "Green", "Blue"].map(|k| n.attribute(k).and_then(|v| v.parse::<u16>().ok()).unwrap_or(0).min(255) as u8);
        }
        Ok(s)
    }

    pub fn to_xml(&self, mouse: Mouse) -> String {
        let spec = mouse.spec();
        let cap = |b| if b { "True" } else { "False" };
        let dpi = |d: &Dpi| format!("<Dpi Linked=\"{}\" X=\"{}\" Y=\"{}\" />", cap(d.linked), d.x, d.y);
        let mut o = format!("<?xml version=\"1.0\" encoding=\"utf-16\"?>\r\n<{}>\r\n  <ProfileSettings Type=\"PMW3389\">\r\n", spec.xml_root);
        let _ = write!(o, "    <AngleSnap Value=\"{}\" />\r\n    <DpiValues>\r\n", cap(self.angle_snap));
        for d in &self.dpi {
            let _ = write!(o, "      {}\r\n", dpi(d));
        }
        o.push_str("    </DpiValues>\r\n    <FeatureMapping>\r\n");
        for f in Feature::ALL {
            if let Some(b) = self.feature(f) {
                let _ = write!(o, "      <Feature Id=\"{}\" Assignment=\"{}\" />\r\n", f.xml_id(), spec.buttons[b].xml);
            }
        }
        let mult: String = self.dpi_multiply.chars().filter(|c| !"<>&\"".contains(*c)).collect();
        let _ = write!(o, "    </FeatureMapping>\r\n    <PollRate Value=\"_{}\" />\r\n    <PrecisionAim>\r\n      {}\r\n    </PrecisionAim>\r\n    <DpiMultiply Value=\"{mult}\" />\r\n", self.poll_rate, dpi(&self.precision));
        if spec.lighting {
            let l = &self.lighting;
            o.push_str("    <LedColourZones>\r\n");
            for [r, g, b] in l.zones {
                let _ = write!(o, "      <LedColourZone Red=\"{r}\" Green=\"{g}\" Blue=\"{b}\" />\r\n");
            }
            let _ = write!(o, "    </LedColourZones>\r\n    <LedEffect EffectType=\"{}\" Duration=\"{}\" Brightness=\"{}\" />\r\n", l.effect.xml_id(), l.speed, l.brightness);
        }
        let _ = write!(o, "  </ProfileSettings>\r\n</{}>\r\n", spec.xml_root);
        o
    }
}
