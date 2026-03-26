//! Kizuna state machine types — enum variants encode all kizuna UI state.
//!
//! Follows the same pattern as Somniel's `PhotoState` in `state_machine.rs`:
//! context-carrying variants with builder methods, invalid states unrepresentable.
//!
//! Uses the same tick-driven transition pattern as Somniel: ACall/BCall set
//! Transition(ctx) + return BasicMenuResult::new() (menu stays alive). The tick
//! checks ButtonMask.all_released(), then close_kizuna_menus() + dispatch.
//! Only keyboard, dialog, and SpotApply still use child-died detection.

// ============================================
// Menu Types
// ============================================

/// Which kizuna menu is open (child proc bound to PMS).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KizunaMenuMode {
    Command,
    Camera,
    CharControl,
    Locator,
    SpotList,
    SceneList,
    Light,
    TimeOfDay,
}

/// Where to return when B-cancel exits a menu or keyboard.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KizunaReturnTarget {
    FreeCam,
    CharacterControl,
}

// ============================================
// Menu Context
// ============================================

/// Context for an active kizuna menu.
#[derive(Clone, Debug)]
pub struct KizunaMenuContext {
    /// Which menu is open
    pub mode: KizunaMenuMode,
    /// Where B-cancel returns to
    pub return_to: KizunaReturnTarget,
}

impl KizunaMenuContext {
    pub fn new(mode: KizunaMenuMode, return_to: KizunaReturnTarget) -> Self {
        Self { mode, return_to }
    }

    /// Command/Camera/Locator/SpotList menus default to returning to FreeCam.
    pub fn from_free_cam(mode: KizunaMenuMode) -> Self {
        Self { mode, return_to: KizunaReturnTarget::FreeCam }
    }

    /// CharControl menu always returns to CharacterControl stage 1.
    pub fn char_control() -> Self {
        Self {
            mode: KizunaMenuMode::CharControl,
            return_to: KizunaReturnTarget::CharacterControl,
        }
    }
}

// ============================================
// Keyboard Context
// ============================================

/// What keyboard input is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KizunaKeyboardPurpose {
    /// Naming a photo spot to save
    SpotName,
    /// Naming a scene to save
    SceneName,
    /// Editing a camera field
    CameraField(crate::camera_control::CameraField),
    /// Editing a character field
    CharField(crate::types::CharacterField),
    /// Editing a light field
    LightField(crate::light_control::LightField),
    /// Renaming a kizuna scene by index
    RenamingScene(usize),
    /// Renaming a photo spot by index
    RenamingSpot(usize),
}

/// Context for an active software keyboard.
#[derive(Clone, Debug)]
pub struct KizunaKeyboardContext {
    /// What we're editing
    pub purpose: KizunaKeyboardPurpose,
    /// Where to return after keyboard closes
    pub return_to: KizunaReturnTarget,
}

impl KizunaKeyboardContext {
    pub fn new(purpose: KizunaKeyboardPurpose, return_to: KizunaReturnTarget) -> Self {
        Self { purpose, return_to }
    }

    pub fn for_spot_name(return_to: KizunaReturnTarget) -> Self {
        Self { purpose: KizunaKeyboardPurpose::SpotName, return_to }
    }

    pub fn for_camera_field(field: crate::camera_control::CameraField, return_to: KizunaReturnTarget) -> Self {
        Self { purpose: KizunaKeyboardPurpose::CameraField(field), return_to }
    }

    pub fn for_char_field(field: crate::types::CharacterField) -> Self {
        Self {
            purpose: KizunaKeyboardPurpose::CharField(field),
            return_to: KizunaReturnTarget::CharacterControl,
        }
    }

    pub fn for_light_field(field: crate::light_control::LightField, return_to: KizunaReturnTarget) -> Self {
        Self { purpose: KizunaKeyboardPurpose::LightField(field), return_to }
    }
}

// ============================================
// Transition Types (tick-driven, parallel to Somniel)
// ============================================

use crate::state_machine::ButtonMask;

/// Where a kizuna transition leads after buttons are released.
#[derive(Clone, Debug)]
pub enum KizunaTransitionTarget {
    Walking,
    FreeCam,
    CharacterControl,
    // Menu/action transitions (absorbed from former KizunaPendingAction)
    OpenMenu(KizunaMenuMode),
    OpenSpotSaveKeyboard,
    OpenSceneSaveKeyboard,
    OpenCameraKeyboard { field: crate::camera_control::CameraField },
    OpenCharKeyboard { field: crate::types::CharacterField },
    OpenLightKeyboard { field: crate::light_control::LightField },
    OpenExitDialog,
    OpenDeleteSceneDialog(usize),
    OpenDeleteSpotDialog(usize),
    OpenRenameSceneKeyboard(usize),
    OpenRenameSpotKeyboard(usize),
    ApplySpot,
    ApplyScene,
    Exit,
}

/// Context for a tick-driven transition. Parallel to Somniel's TransitionContext.
/// ACall/BCall set this + return BasicMenuResult::new(); the tick waits for
/// button release then dispatches via complete_kizuna_transition().
#[derive(Clone, Debug)]
pub struct KizunaTransitionContext {
    pub target: KizunaTransitionTarget,
    pub waiting_for: ButtonMask,
    pub return_to: KizunaReturnTarget,
}

// ============================================
// Dialog Purpose
// ============================================

/// What a kizuna dialog is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KizunaDialogPurpose {
    ExitConfirm,
    DeleteScene(usize),
    DeleteSpot(usize),
}

// ============================================
// Main State Enum
// ============================================

/// Kizuna state machine — single source of truth for kizuna UI state.
///
/// Parallels `PhotoState` from `state_machine.rs`. Each variant carries
/// exactly the context needed for that state; boolean flags are eliminated.
#[derive(Clone, Debug)]
pub enum KizunaState {
    /// Not in kizuna free cam — normal hub walking
    Walking,
    /// Waiting for button release to prevent input leaking (tick-driven)
    Transition(KizunaTransitionContext),
    /// Free camera active, processing camera input
    FreeCam,
    /// Direct character placement — sticks move/rotate character
    CharacterControl,
    /// Child proc menu active (Command, Camera, CharControl, Locator, SpotList)
    Menu(KizunaMenuContext),
    /// Software keyboard active (spot name, camera field, char field)
    Keyboard(KizunaKeyboardContext),
    /// Dialog open (exit confirm, delete scene/spot)
    Dialog(KizunaDialogPurpose),
    /// Vanilla photo menu open (slot selector, edit dispos, or submenu),
    /// bound to HubSequence, waiting for child-died via m_Child null check.
    VanillaMenus,
    /// Photo spot apply proc running
    SpotApply,
    /// Scene restore proc running
    SceneRestore,
}

impl Default for KizunaState {
    fn default() -> Self {
        KizunaState::Walking
    }
}
