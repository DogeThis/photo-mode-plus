//! State machine for PhotoMode+
//!
//! Replaces 15+ independent boolean flags with a single state enum.
//! Invalid states are unrepresentable by design.

use crate::types::{CharacterField, FreeCamState, MenuMode};

/// Main state machine - only ONE state at a time.
/// This is the unified superset covering both Somniel and Kizuna paths.
#[derive(Clone, Debug)]
pub enum PhotoState {
    /// Not in photo mode (hooks pass through to game).
    /// Somniel: between photo sessions. Kizuna: normal hub walking.
    Inactive,

    /// Free camera active, processing input
    /// MINUS opens PhotoCommand, R3 opens CameraControl, L3 opens CharacterControl
    FreeCam,

    /// Character control mode - sticks directly control character position/rotation
    /// No menu visible. L3 opens precision menu, B returns to FreeCam.
    CharacterControl,

    /// Menu open - camera input blocked, menu handles input via vtable
    Menu(MenuContext),

    /// Software keyboard open - all input blocked, polling for result
    Keyboard(KeyboardContext),

    /// Yes/No dialog open - waiting for user choice
    Dialog(DialogContext),

    /// Async character restore in progress
    /// Input blocked, waiting for proc to complete
    Restoring(RestoreContext),

    /// Transitioning between states (waiting for button release)
    /// Prevents input from leaking to game or triggering immediate actions
    Transition(TransitionContext),

    /// Vanilla photo menus open (slot selector, edit dispos, or submenu).
    /// Kizuna-only: bound to HubSequence, waiting for child-died via m_Child null check.
    VanillaMenus,

    /// Async operation in progress (spot apply, scene restore).
    /// Input blocked, waiting for proc to complete.
    AsyncOp(AsyncOpKind),
}

/// What kind of async operation is running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AsyncOpKind {
    /// Photo spot apply proc — applying slot positions after camera already set
    SpotApply,
    /// Scene restore proc — loading characters from scene data
    SceneRestore,
}

impl Default for PhotoState {
    fn default() -> Self {
        PhotoState::Inactive
    }
}

// ============================================
// Menu Context
// ============================================

#[derive(Clone, Debug)]
pub struct MenuContext {
    /// Which menu is open
    pub mode: MenuMode,

    /// Current cursor position (for reopening at same spot)
    pub highlighted_slot: usize,

    /// Camera state when menu was opened (for restore on cancel)
    /// Only set for menus that preview (LoadPreset) or allow edits (CameraControl)
    pub original_camera: Option<FreeCamState>,
}

impl MenuContext {
    pub fn new(mode: MenuMode) -> Self {
        Self {
            mode,
            highlighted_slot: 0,
            original_camera: None,
        }
    }

    pub fn with_camera_backup(mut self, camera: FreeCamState) -> Self {
        self.original_camera = Some(camera);
        self
    }

    pub fn with_slot(mut self, slot: usize) -> Self {
        self.highlighted_slot = slot;
        self
    }
}

// ============================================
// Keyboard Context
// ============================================

#[derive(Clone, Debug)]
pub struct KeyboardContext {
    /// What we're using the keyboard for
    pub purpose: KeyboardPurpose,

    /// Which menu to return to after keyboard closes (if any)
    pub return_to: Option<MenuMode>,

    /// Frame when keyboard was opened (for polling delay)
    pub frame_opened: u32,

    /// Camera state to restore if keyboard is cancelled (for CameraControl)
    pub original_camera: Option<FreeCamState>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyboardPurpose {
    /// Naming a new scene to save
    NamingNewScene,

    /// Overwriting an existing scene (with new name)
    OverwritingScene(usize),

    /// Renaming an existing scene (from Load menu)
    RenamingScene(usize),

    /// Editing a camera field value
    EditingCameraField(crate::camera_control::CameraField),

    /// Editing a character field value
    EditingCharacterField(CharacterField),

    /// Editing a light field value
    EditingLightField(crate::light_control::LightField),

    /// Naming a photo spot to save (kizuna)
    NamingSpot,

    /// Naming a kizuna scene to save
    NamingKizunaScene,
}

impl KeyboardContext {
    pub fn for_naming(frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::NamingNewScene,
            return_to: None,  // Goes to FreeCam after save
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_overwrite(slot: usize, frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::OverwritingScene(slot),
            return_to: None,  // Goes to FreeCam after save
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_rename(slot: usize, frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::RenamingScene(slot),
            return_to: Some(MenuMode::LoadPreset),  // Returns to Load menu
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_camera_field(field: crate::camera_control::CameraField, frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::EditingCameraField(field),
            return_to: Some(MenuMode::CameraControl),
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_character_field(field: CharacterField, frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::EditingCharacterField(field),
            return_to: Some(MenuMode::CharacterControl),  // Returns to Character Control menu
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_light_field(field: crate::light_control::LightField, frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::EditingLightField(field),
            return_to: Some(MenuMode::LightControl),
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_spot_name(frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::NamingSpot,
            return_to: None,  // Goes to FreeCam after save
            frame_opened: frame,
            original_camera: None,
        }
    }

    pub fn for_kizuna_scene_name(frame: u32) -> Self {
        Self {
            purpose: KeyboardPurpose::NamingKizunaScene,
            return_to: None,  // Goes to FreeCam after save
            frame_opened: frame,
            original_camera: None,
        }
    }
}

// ============================================
// Dialog Context
// ============================================

#[derive(Clone, Debug)]
pub struct DialogContext {
    /// What dialog is showing
    pub purpose: DialogPurpose,

    /// Which menu to return to after dialog closes
    pub return_to: MenuMode,

    /// Slot that was highlighted when dialog opened
    pub highlighted_slot: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DialogPurpose {
    /// Confirming scene deletion
    ConfirmDeleteScene(usize),
    /// Confirming scene save success
    SaveConfirmation,
    /// Confirming scene rename success
    RenameConfirmation,
    /// Confirming exit from kizuna photo mode
    ExitConfirmation,
}

impl DialogContext {
    pub fn for_delete(scene_index: usize, highlighted_slot: usize) -> Self {
        Self {
            purpose: DialogPurpose::ConfirmDeleteScene(scene_index),
            return_to: MenuMode::LoadPreset,
            highlighted_slot,
        }
    }

    pub fn for_save_confirm() -> Self {
        Self {
            purpose: DialogPurpose::SaveConfirmation,
            return_to: MenuMode::None,
            highlighted_slot: 0,
        }
    }

    pub fn for_rename_confirm() -> Self {
        Self {
            purpose: DialogPurpose::RenameConfirmation,
            return_to: MenuMode::LoadPreset,
            highlighted_slot: 0,
        }
    }

    pub fn for_exit_confirm() -> Self {
        Self {
            purpose: DialogPurpose::ExitConfirmation,
            return_to: MenuMode::None,
            highlighted_slot: 0,
        }
    }
}

// ============================================
// Restore Context (Async Character Loading)
// ============================================

#[derive(Clone, Debug)]
pub struct RestoreContext {
    /// Total number of characters to restore
    pub total_characters: usize,

    /// Current character index being restored
    pub current_index: usize,
}

impl RestoreContext {
    pub fn new(total: usize) -> Self {
        Self {
            total_characters: total,
            current_index: 0,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.current_index >= self.total_characters
    }

    pub fn advance(&mut self) {
        self.current_index += 1;
    }
}

// ============================================
// Transition Context (Button Release Waiting)
// ============================================

#[derive(Clone, Debug)]
pub struct TransitionContext {
    /// Where we're transitioning to
    pub target: TransitionTarget,

    /// Which buttons must be released before completing transition
    pub waiting_for: ButtonMask,
}

#[derive(Clone, Debug)]
pub enum TransitionTarget {
    /// Close menu stack entirely, return to free camera
    FreeCam,

    /// Go back to parent menu
    ParentMenu(MenuMode),

    /// Reopen a menu (e.g., after dialog/keyboard)
    ReopenMenu {
        mode: MenuMode,
        slot: usize,
        original_camera: Option<FreeCamState>,
    },

    /// Return to character control mode (from CharacterControl menu)
    CharacterControlMode,

    /// Return to inactive state (kizuna: resume hub walking)
    Inactive,

    /// Open a specific menu (used when ACall triggers a new menu)
    OpenMenu(MenuMode),

    /// Open software keyboard for a specific purpose
    OpenKeyboard {
        purpose: KeyboardPurpose,
        return_to: Option<MenuMode>,
    },

    /// Open exit confirmation dialog (kizuna)
    OpenExitDialog,

    /// Start an async operation (spot apply, scene restore)
    StartAsyncOp(AsyncOpKind),

    /// Exit photo mode entirely
    Exit,
}

impl TransitionContext {
    pub fn to_free_cam(buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::FreeCam,
            waiting_for: buttons,
        }
    }

    pub fn to_parent(parent: MenuMode, buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::ParentMenu(parent),
            waiting_for: buttons,
        }
    }

    pub fn to_reopen(mode: MenuMode, slot: usize, original_camera: Option<FreeCamState>, buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::ReopenMenu { mode, slot, original_camera },
            waiting_for: buttons,
        }
    }

    pub fn to_character_control(buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::CharacterControlMode,
            waiting_for: buttons,
        }
    }

    pub fn to_inactive(buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::Inactive,
            waiting_for: buttons,
        }
    }

    pub fn to_open_menu(mode: MenuMode, buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::OpenMenu(mode),
            waiting_for: buttons,
        }
    }

    pub fn to_keyboard(purpose: KeyboardPurpose, return_to: Option<MenuMode>, buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::OpenKeyboard { purpose, return_to },
            waiting_for: buttons,
        }
    }

    pub fn to_exit_dialog(buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::OpenExitDialog,
            waiting_for: buttons,
        }
    }

    pub fn to_async_op(kind: AsyncOpKind, buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::StartAsyncOp(kind),
            waiting_for: buttons,
        }
    }

    pub fn to_exit(buttons: ButtonMask) -> Self {
        Self {
            target: TransitionTarget::Exit,
            waiting_for: buttons,
        }
    }
}

// ============================================
// Button Mask (for tracking button releases)
// ============================================

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ButtonMask: u8 {
        const A  = 0b0000_0001;
        const B  = 0b0000_0010;
        const X  = 0b0000_0100;
        const Y  = 0b0000_1000;
        const R3 = 0b0001_0000;
        const L3 = 0b0010_0000;
    }
}

impl ButtonMask {
    /// Check if all tracked buttons are currently released
    /// Pass the current button state from Pad
    pub fn all_released(&self, a: bool, b: bool, x: bool, y: bool, r3: bool, l3: bool) -> bool {
        (!self.contains(ButtonMask::A) || !a) &&
        (!self.contains(ButtonMask::B) || !b) &&
        (!self.contains(ButtonMask::X) || !x) &&
        (!self.contains(ButtonMask::Y) || !y) &&
        (!self.contains(ButtonMask::R3) || !r3) &&
        (!self.contains(ButtonMask::L3) || !l3)
    }
}

// ============================================
// State Transition Helpers
// ============================================

/// Menu hierarchy for B button navigation:
/// ```text
/// FreeCam
///   ├── PhotoCommand (MINUS) ──── B → FreeCam
///   │     ├── LoadPreset    ──── B → PhotoCommand
///   │     ├── SavePreset    ──── B → PhotoCommand
///   │     └── TimeOfDay     ──── B → PhotoCommand
///   ├── CameraControl (R3)  ──── B → FreeCam
///   └── CharacterControl (L3) ── B → CharacterControlMode
/// ```
pub fn parent_menu_for(mode: MenuMode) -> Option<MenuMode> {
    match mode {
        MenuMode::None => None,
        MenuMode::PhotoCommand => None,  // B goes to FreeCam
        MenuMode::LoadPreset => Some(MenuMode::PhotoCommand),
        MenuMode::SavePreset => Some(MenuMode::PhotoCommand),
        MenuMode::TimeOfDay => Some(MenuMode::PhotoCommand),
        MenuMode::CameraControl => None,  // B goes to FreeCam
        MenuMode::CharacterControl => None,  // B goes to CharacterControlMode (special-cased in custom_b_call)
        MenuMode::LightControl => None,  // B goes to FreeCam
        MenuMode::Teleport => None,  // B goes to CharacterControlMode (special-cased)
        MenuMode::Expression => None,  // B goes to CharacterControlMode (special-cased)
        // Kizuna submenus — all return to FreeCam on B
        MenuMode::SpotList => None,
        MenuMode::SceneList => None,
        MenuMode::Locator => None,
    }
}
