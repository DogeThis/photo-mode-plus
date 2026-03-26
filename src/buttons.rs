//! Centralized button mappings for all mod controls.
//!
//! Change the action constants below to remap controls, then rebuild and deploy.
//! Each constant maps a logical action to a physical controller button.

use engage::pad::Pad;
use crate::state_machine::ButtonMask;

// ============================================
// Button Type
// ============================================

/// A physical controller button, represented as its NpadButton bit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Button(u64);

impl Button {
    pub const A: Self = Self(1 << 0);
    pub const B: Self = Self(1 << 1);
    pub const X: Self = Self(1 << 2);
    pub const Y: Self = Self(1 << 3);
    pub const L3: Self = Self(1 << 4);  // Left stick click
    pub const R3: Self = Self(1 << 5);  // Right stick click
    pub const L: Self = Self(1 << 6);   // Left shoulder
    pub const R: Self = Self(1 << 7);   // Right shoulder
    pub const ZL: Self = Self(1 << 8);
    pub const ZR: Self = Self(1 << 9);
    pub const PLUS: Self = Self(1 << 10);
    pub const MINUS: Self = Self(1 << 11);
    pub const DPAD_LEFT: Self = Self(1 << 12);
    pub const DPAD_UP: Self = Self(1 << 13);
    pub const DPAD_RIGHT: Self = Self(1 << 14);
    pub const DPAD_DOWN: Self = Self(1 << 15);

    /// Raw NpadButton bit value.
    pub const fn bit(self) -> u64 { self.0 }

    /// Check if held this frame (reads pad.npad_state).
    pub fn held(self, pad: &Pad) -> bool {
        unsafe {
            let npad_ptr = &pad.npad_state as *const _ as *const u8;
            let buttons = *(npad_ptr.add(0x08) as *const u64);
            (buttons & self.0) != 0
        }
    }

    /// Check if pressed this frame — edge detection (held now, not held last frame).
    pub fn pressed(self, pad: &Pad) -> bool {
        self.held(pad) && !self.held_old(pad)
    }

    fn held_old(self, pad: &Pad) -> bool {
        unsafe {
            let old_ptr = &pad.old_buttons as *const _ as *const u8;
            let old_buttons = *(old_ptr as *const u64);
            (old_buttons & self.0) != 0
        }
    }

    /// Convert to ButtonMask for the transition waiting system.
    /// Returns empty mask for buttons without a ButtonMask mapping.
    pub fn to_mask(self) -> ButtonMask {
        match self.0 {
            x if x == Self::A.0 => ButtonMask::A,
            x if x == Self::B.0 => ButtonMask::B,
            x if x == Self::X.0 => ButtonMask::X,
            x if x == Self::Y.0 => ButtonMask::Y,
            x if x == Self::R3.0 => ButtonMask::R3,
            x if x == Self::L3.0 => ButtonMask::L3,
            _ => ButtonMask::empty(),
        }
    }
}

// ============================================
// Action Mappings — change these to remap controls
// ============================================

// -- FreeCam mode --

/// Enter character control mode from FreeCam.
pub const ENTER_CHAR_CONTROL: Button = Button::A;

/// Open Photo Command menu (save/load/spots).
pub const OPEN_PHOTO_CMD: Button = Button::MINUS;

/// Open Camera Control precision menu (R3 menu).
pub const OPEN_CAMERA_CTRL: Button = Button::R3;

// -- CharacterControl mode --

/// Primary exit from character control (cancel/back).
pub const EXIT_CHAR_CONTROL_CANCEL: Button = Button::B;

/// Secondary exit from character control (toggle off — same as enter).
pub const EXIT_CHAR_CONTROL_TOGGLE: Button = Button::A;

/// Open character control precision menu (position/rotation values).
pub const OPEN_PRECISION_MENU: Button = Button::MINUS;

/// Open teleport menu.
pub const OPEN_TELEPORT: Button = Button::X;

/// Open expression override menu.
pub const OPEN_EXPRESSION: Button = Button::PLUS;

/// Cycle to previous character slot.
pub const PREV_SLOT: Button = Button::L;

/// Cycle to next character slot.
pub const NEXT_SLOT: Button = Button::R;

/// Toggle foot IK (grounding) for current character slot.
pub const TOGGLE_GROUNDING: Button = Button::L3;

/// Cycle look-at target forward.
pub const LOOK_AT_NEXT: Button = Button::ZR;

/// Cycle look-at target backward.
pub const LOOK_AT_PREV: Button = Button::ZL;

// -- Menu --

/// Modifier button: hold + D-pad/stick to shift menu position left/right.
pub const MENU_SHIFT_MODIFIER: Button = Button::ZL;
