/// Apple CGEventFlags bitmasks matching CoreGraphics.
pub mod cg_flags {
    pub const SHIFT: u64 = 0x0002_0000;
    pub const CONTROL: u64 = 0x0004_0000;
    pub const ALTERNATE: u64 = 0x0008_0000;
    pub const COMMAND: u64 = 0x0010_0000;
}

/// Complete USB HID Usage ID -> Apple Carbon `kVK_*` virtual keycode table.
pub fn hid_to_macos_vk(hid: u16) -> Option<u16> {
    match hid {
        // Letters A-Z (Carbon kVK_ANSI_* are non-sequential)
        0x04 => Some(0x00), // A
        0x05 => Some(0x0B), // B
        0x06 => Some(0x08), // C
        0x07 => Some(0x02), // D
        0x08 => Some(0x0E), // E
        0x09 => Some(0x03), // F
        0x0A => Some(0x05), // G
        0x0B => Some(0x04), // H
        0x0C => Some(0x22), // I
        0x0D => Some(0x26), // J
        0x0E => Some(0x28), // K
        0x0F => Some(0x25), // L
        0x10 => Some(0x2E), // M
        0x11 => Some(0x2D), // N
        0x12 => Some(0x1F), // O
        0x13 => Some(0x23), // P
        0x14 => Some(0x0C), // Q
        0x15 => Some(0x0F), // R
        0x16 => Some(0x01), // S
        0x17 => Some(0x11), // T
        0x18 => Some(0x20), // U
        0x19 => Some(0x09), // V
        0x1A => Some(0x0D), // W
        0x1B => Some(0x07), // X
        0x1C => Some(0x10), // Y
        0x1D => Some(0x06), // Z
        // Numbers 1-9, 0
        0x1E => Some(0x12), // 1
        0x1F => Some(0x13), // 2
        0x20 => Some(0x14), // 3
        0x21 => Some(0x15), // 4
        0x22 => Some(0x17), // 5
        0x23 => Some(0x16), // 6
        0x24 => Some(0x1A), // 7
        0x25 => Some(0x1C), // 8
        0x26 => Some(0x19), // 9
        0x27 => Some(0x1D), // 0
        // Control & Navigation
        0x28 => Some(0x24), // Return
        0x29 => Some(0x35), // Escape
        0x2A => Some(0x33), // Delete (Backspace)
        0x2B => Some(0x30), // Tab
        0x2C => Some(0x31), // Space
        // F1-F12
        0x3A => Some(0x7A), // F1
        0x3B => Some(0x78), // F2
        0x3C => Some(0x63), // F3
        0x3D => Some(0x76), // F4
        0x3E => Some(0x60), // F5
        0x3F => Some(0x61), // F6
        0x40 => Some(0x62), // F7
        0x41 => Some(0x64), // F8
        0x42 => Some(0x65), // F9
        0x43 => Some(0x6D), // F10
        0x44 => Some(0x67), // F11
        0x45 => Some(0x6F), // F12
        0x49 => Some(0x72), // Insert / Help
        0x4A => Some(0x73), // Home
        0x4B => Some(0x74), // PageUp
        0x4C => Some(0x75), // ForwardDelete
        0x4D => Some(0x77), // End
        0x4E => Some(0x79), // PageDown
        0x4F => Some(0x7C), // Right Arrow
        0x50 => Some(0x7B), // Left Arrow
        0x51 => Some(0x7D), // Down Arrow
        0x52 => Some(0x7E), // Up Arrow
        // Modifiers
        0xE0 => Some(0x3B), // LControl
        0xE1 => Some(0x38), // LShift
        0xE2 => Some(0x3A), // LOption/Alt
        0xE3 => Some(0x37), // LCommand
        0xE4 => Some(0x3E), // RControl
        0xE5 => Some(0x3C), // RShift
        0xE6 => Some(0x3D), // ROption/Alt
        0xE7 => Some(0x36), // RCommand
        _ => None,
    }
}

pub fn modifiers_to_cg_flags(mod_bits: u8) -> u64 {
    let mut flags = 0u64;
    if (mod_bits & eman_proto::modifier_bits::CTRL) != 0 {
        flags |= cg_flags::CONTROL;
    }
    if (mod_bits & eman_proto::modifier_bits::ALT) != 0 {
        flags |= cg_flags::ALTERNATE;
    }
    if (mod_bits & eman_proto::modifier_bits::SHIFT) != 0 {
        flags |= cg_flags::SHIFT;
    }
    if (mod_bits & eman_proto::modifier_bits::META) != 0 {
        flags |= cg_flags::COMMAND;
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hid_to_macos_vk_and_flags() {
        assert_eq!(hid_to_macos_vk(0x04), Some(0x00)); // A
        assert_eq!(hid_to_macos_vk(0x28), Some(0x24)); // Return
        assert_eq!(hid_to_macos_vk(0xE3), Some(0x37)); // LCommand
        assert_eq!(hid_to_macos_vk(0x4F), Some(0x7C)); // Right Arrow
        let flags = modifiers_to_cg_flags(
            eman_proto::modifier_bits::META | eman_proto::modifier_bits::SHIFT,
        );
        assert_eq!(flags, cg_flags::COMMAND | cg_flags::SHIFT);
    }
}
