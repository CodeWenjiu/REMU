//! Input state shared by the window host (render thread) and the mouse/keyboard
//! devices (register readers).

/// UI-agnostic logical key kind, written to the keyboard MMIO registers as a
/// u32 discriminant.
///
/// The discriminant **is the unicode code point Slint's `Key` enum expects**
/// (see `slint::platform::Key`), and must stay in sync with `remu_hal::KeyKind`
/// (the app-side HAL decodes the register with the same mapping): None=0,
/// Enter=`\n`(0x0a), Escape=0x1b, Up=0xF700, Down=0xF701, Left=0xF702,
/// Right=0xF703, Tab=0x09, Backspace=0x08, Space=0x20, Shift=0x10,
/// Control=0x11, Alt=0x12, Meta=0x17.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum KeyKind {
    /// Printable key (see `text`) or a key we don't model.
    #[default]
    None = 0,
    /// Slint `Key::Return` = `\n`.
    Enter = '\n' as u32,
    /// Slint `Key::Escape`.
    Escape = 0x1B,
    /// Slint `Key::UpArrow`.
    Up = 0xF700,
    /// Slint `Key::DownArrow`.
    Down = 0xF701,
    /// Slint `Key::LeftArrow`.
    Left = 0xF702,
    /// Slint `Key::RightArrow`.
    Right = 0xF703,
    /// Slint `Key::Tab`.
    Tab = 0x09,
    /// Slint `Key::Backspace`.
    Backspace = 0x08,
    /// Slint `Key::Space`.
    Space = 0x20,
    /// Slint `Key::Shift`.
    Shift = 0x10,
    /// Slint `Key::Control`.
    Control = 0x11,
    /// Slint `Key::Alt`.
    Alt = 0x12,
    /// Slint `Key::Meta`.
    Meta = 0x17,
}

impl From<winit::keyboard::Key> for KeyKind {
    fn from(key: winit::keyboard::Key) -> Self {
        use winit::keyboard::NamedKey;
        match key {
            winit::keyboard::Key::Named(NamedKey::Enter) => KeyKind::Enter,
            winit::keyboard::Key::Named(NamedKey::Escape) => KeyKind::Escape,
            winit::keyboard::Key::Named(NamedKey::ArrowUp) => KeyKind::Up,
            winit::keyboard::Key::Named(NamedKey::ArrowDown) => KeyKind::Down,
            winit::keyboard::Key::Named(NamedKey::ArrowLeft) => KeyKind::Left,
            winit::keyboard::Key::Named(NamedKey::ArrowRight) => KeyKind::Right,
            winit::keyboard::Key::Named(NamedKey::Tab) => KeyKind::Tab,
            winit::keyboard::Key::Named(NamedKey::Backspace) => KeyKind::Backspace,
            winit::keyboard::Key::Named(NamedKey::Space) => KeyKind::Space,
            winit::keyboard::Key::Named(NamedKey::Shift) => KeyKind::Shift,
            winit::keyboard::Key::Named(NamedKey::Control) => KeyKind::Control,
            winit::keyboard::Key::Named(NamedKey::Alt) => KeyKind::Alt,
            winit::keyboard::Key::Named(NamedKey::Meta) => KeyKind::Meta,
            _ => KeyKind::None,
        }
    }
}

/// Shared mouse position + buttons (render thread writes, device reads).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MouseState {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) buttons: u32,
    /// Set once the mouse has moved (distinguishes "no mouse yet" from (0,0)).
    pub(crate) valid: bool,
}

/// Shared keyboard state (render thread writes, device reads).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeyboardState {
    /// Physical key code (winit `PhysicalKey::Code` value).
    pub(crate) code: u32,
    /// Whether the last event was a press (true) or release (false).
    pub(crate) down: bool,
    /// Last text character (if printable), else 0.
    pub(crate) text: u32,
    /// Logical key kind discriminant for non-printable keys (see [`KeyKind`]).
    pub(crate) key_kind: u32,
    /// Monotonic event sequence number, incremented on every key event.
    pub(crate) seq: u32,
    /// Set once a key event has occurred.
    pub(crate) valid: bool,
    /// Live NES joypad button bitmask (render thread maintains; press sets,
    /// release clears). This is the *current held* state, so slow frame rates
    /// don't drop quick taps that are still held when the app polls.
    pub(crate) buttons: u8,
}
