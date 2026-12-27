#!/bin/sh
# Fails if a plain `cargo test` could reach a real mouse. Only tests/hardware.rs may open devices,
# and every test in it must be #[ignore]d. The other tests use simulated mice.
set -eu
cd "$(dirname "$0")/.."
if grep -rnE 'Hidraw|hid::find|/dev/' tests --include='*.rs' --exclude=hardware.rs; then
    echo "The tests above open a real device. Use a simulated mouse, or move them to tests/hardware.rs."
    exit 1
fi
awk '
    /^[ \t]*#\[test\]/ { if (open) bad = 1; open = 1; ignored = 0 }
    /^[ \t]*#\[ignore/ { ignored = 1 }
    /^[ \t]*(pub )?fn / { if (open && !ignored) { print FILENAME ":" FNR ": missing #[ignore]"; bad = 1 } open = 0; ignored = 0 }
    END { exit bad }
' tests/hardware.rs
