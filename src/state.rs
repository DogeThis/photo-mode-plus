//! Global state management for PhotoMode+
//!
//! v0.17.0: Using unified state machine (PHOTO_STATE)
//! Old boolean flags have been removed - use PHOTO_STATE for all state queries.

use engage::menu::{BasicMenu, BasicMenuItem};
use crate::types::{FreeCamState, ScenePreset, ScenePresetFile, Vector3};
use crate::state_machine::PhotoState;

// ============================================
// PRIMARY STATE MACHINE
// ============================================

/// The unified state machine - single source of truth for UI state.
/// See state_machine.rs for all state types and transitions.
pub static mut PHOTO_STATE: PhotoState = PhotoState::Inactive;

// ============================================
// Free Camera State (runtime values, not UI state)
// ============================================

/// Current free camera position, rotation, FOV, and speed settings
pub static mut FREE_CAM_STATE: FreeCamState = FreeCamState {
    position: Vector3::ZERO,
    euler: Vector3::ZERO,
    fov: 60.0,
    move_speed: 2.0,
    look_speed: 60.0,
};

/// Whether free camera has been initialized (read initial position from game)
pub static mut FREE_CAM_INITIALIZED: bool = false;

/// Original camera state when entering photo mode or opening certain menus
/// Used by Reset Camera (R3 menu) to restore to original position
pub static mut ORIGINAL_CAM_STATE: Option<FreeCamState> = None;

// ============================================
// Menu References (needed for closing menus)
// ============================================

/// Reference to the currently open preset menu (Load/Save/PhotoCommand/TimeOfDay)
pub static mut PRESET_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;

/// Reference to the currently open camera control menu (R3)
pub static mut CAMERA_CONTROL_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;

// ============================================
// Photo Mode Context (external game state, not UI state)
// ============================================

/// Reference to the current PhotographSequence (set by hooks)
pub static mut PHOTOGRAPH_SEQUENCE: Option<&'static crate::photography::PhotographSequence> = None;

/// Current photo zone name for per-zone presets
pub static mut CURRENT_ZONE: Option<String> = None;

/// Current zone display name (localized) for UI display
pub static mut CURRENT_ZONE_DISPLAY: Option<String> = None;

/// Current timezone (0=Morning, 1=Day, 2=Evening, 3=Night)
pub static mut CURRENT_TIMEZONE: i32 = 1;

/// Original timezone when entering photo mode (for restore on exit)
pub static mut ORIGINAL_TIMEZONE: Option<i32> = None;

/// Index of the last successfully loaded scene (for Reset Camera)
pub static mut LAST_LOADED_SCENE_INDEX: Option<usize> = None;

// ============================================
// Frame/Timing State
// ============================================

/// Global frame counter (always increments in Update hook)
pub static mut GLOBAL_FRAME: u32 = 0;

/// Photo capture countdown - when > 0, counts down each tick in FreeCam.
/// When it reaches 0, calls trigger_photo_capture_direct().
/// Gives time for menu close animation to finish before screenshot.
pub static mut PHOTO_CAPTURE_COUNTDOWN: i32 = 0;

/// Reference to the current PhotographModeSequence (the inner camera mode state)
/// This is different from PHOTOGRAPH_SEQUENCE - this is the one whose Tick we hook
pub static mut PHOTOGRAPH_MODE_SEQUENCE: Option<*const u8> = None;

// ============================================
// Scene Preset Data
// ============================================

/// Cached scene presets loaded from disk
pub static mut SCENE_PRESETS: Option<ScenePresetFile> = None;

/// Scene being restored (set before starting proc)
pub static mut PENDING_RESTORE_SCENE: Option<ScenePreset> = None;
