//! Global state management for PhotoMode+

use std::sync::{LazyLock, Mutex};

use engage::menu::{BasicMenu, BasicMenuItem};
use crate::types::{FreeCamState, ScenePreset, ScenePresetFile, Vector3};
use crate::state_machine::PhotoState;

// ============================================
// GcHandle — type-safe wrapper for IL2CPP GC handles
// ============================================

/// Type-safe wrapper for IL2CPP GCHandle (strong root).
/// Prevents accidental use of a raw i32 as a GC handle.
/// IL2CPP's FreeHandle is a no-op for handle 0, so double-free is safe.
#[derive(Clone, Copy)]
pub struct GcHandle(i32);

impl GcHandle {
    /// Empty/invalid handle (no object rooted).
    pub const fn empty() -> Self { GcHandle(0) }

    /// Allocate a strong GC root for a managed object.
    pub unsafe fn root(obj: *const u8) -> Self {
        GcHandle(crate::bindings::gc_handle_alloc(obj, 2, None))
    }

    /// Release the handle, allowing the object to be collected. Zeroes the handle.
    /// IL2CPP's FreeHandle is a no-op for handle 0 (checks type bits, early returns).
    pub unsafe fn free(&mut self) {
        crate::bindings::gc_handle_free(self.0, None);
        self.0 = 0;
    }

    /// Whether this handle currently roots an object.
    pub fn is_valid(&self) -> bool { self.0 != 0 }

    /// Raw handle value (for logging/debugging).
    pub fn raw(&self) -> i32 { self.0 }
}

impl std::fmt::Display for GcHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
use crate::photo_core::PhotoPath;

// ============================================
// PRIMARY STATE MACHINE
// ============================================

/// The unified state machine - single source of truth for UI state.
/// See state_machine.rs for all state types and transitions.
pub static mut PHOTO_STATE: PhotoState = PhotoState::Inactive;

/// Which photo mode entry point is currently active.
/// Set by the entry hooks, read by dispatchers in photo_core.rs.
pub static mut PHOTO_PATH: PhotoPath = PhotoPath::Somniel;

// ============================================
// Kizuna Free Camera State Machine (separate from photo mode)
// ============================================

// Types live in kizuna_state.rs; re-exported here for convenience.
pub use crate::kizuna_state::{
    KizunaState, KizunaTransitionTarget, KizunaTransitionContext, KizunaMenuMode, KizunaReturnTarget, KizunaMenuContext,
    KizunaKeyboardPurpose, KizunaKeyboardContext, KizunaDialogPurpose,
};

/// Whether a kizuna menu/dialog/keyboard is active (buttons should flow to child proc).
pub fn is_kizuna_menu_active() -> bool {
    unsafe {
        matches!(KIZUNA_STATE,
            KizunaState::Menu(_) | KizunaState::Keyboard(_) |
            KizunaState::Dialog(_) | KizunaState::SpotApply | KizunaState::SceneRestore)
    }
}

pub static mut KIZUNA_STATE: KizunaState = KizunaState::Walking;

/// Whether any free cam mode is currently active (photo mode or kizuna)
pub fn is_free_cam_active() -> bool {
    unsafe {
        matches!(PHOTO_STATE, PhotoState::FreeCam)
            || !matches!(KIZUNA_STATE, KizunaState::Walking | KizunaState::Transition(..))

    }
}

/// Whether kizuna is currently suppressing game input
pub fn is_kizuna_blocking_input() -> bool {
    unsafe {
        !matches!(KIZUNA_STATE, KizunaState::Walking)
    }
}


// ============================================
// Per-slot character state
// ============================================

/// Per-slot character state — consolidates look-at, foot IK, component caches, and expression.
#[derive(Clone, Copy)]
pub struct CharSlot {
    /// Look-at target override (None = camera default)
    pub look_at: Option<crate::types::LookAtTarget>,
    /// Foot grounding state (true = grounding ON, default)
    pub foot_ik: bool,
    /// Cached GrounderFBBIK component pointer
    pub grounder_fbbik: *const u8,
    /// Cached Character component pointer
    pub character_ptr: *const u8,
    /// Expression override (None = default/animation-driven, Some(idx) = forced expression)
    pub expression_override: Option<usize>,
}

impl CharSlot {
    pub const fn default() -> Self {
        CharSlot {
            look_at: None,
            foot_ik: true,
            grounder_fbbik: std::ptr::null(),
            character_ptr: std::ptr::null(),
            expression_override: None,
        }
    }
}

// ============================================
// Photo Mode Session — all per-session state in one struct
// ============================================

/// All state that exists while photo mode is active.
/// Reset entirely via `PhotoModeSession::default()` on exit or title return.
pub struct PhotoModeSession {
    // -- Camera --
    /// Current free camera position, rotation, and FOV
    pub cam: FreeCamState,
    /// Whether free camera has been initialized (read initial position from game)
    pub cam_initialized: bool,
    /// Original camera state when entering photo mode (for X-reset)
    pub cam_original: Option<FreeCamState>,
    /// Camera state from last loaded scene (for Y-reset). Snapshot, not index lookup.
    pub cam_last_scene: Option<FreeCamState>,
    /// Camera move speed (user preference, not intrinsic to position)
    pub cam_move_speed: f32,
    /// Sensitivity multiplier for camera move/look
    pub sensitivity: f32,
    /// Y toggle: fast mode active (3x speed boost)
    pub fast_mode: bool,
    /// Frame countdown for photo capture
    pub capture_countdown: i32,

    // -- Photo references --
    /// Reference to the current PhotographSequence (set by hooks)
    pub photograph_sequence: Option<&'static crate::photography::PhotographSequence>,
    /// PhotographModeSequence pointer (for m_IsHelpVisible etc.)
    pub photograph_mode_sequence: Option<*const u8>,

    // -- Character control --
    /// Which character slot is currently being controlled (0-indexed)
    pub char_slot: usize,
    /// Character move speed in placement mode
    pub char_move_speed: f32,
    /// Current character locator position
    pub char_pos: Vector3,
    /// Current character locator Y rotation (yaw)
    pub char_rot_y: f32,
    /// Original position on entering character control (for reset)
    pub char_original_pos: Option<Vector3>,
    /// Original rotation on entering character control (for reset)
    pub char_original_rot_y: Option<f32>,
    /// Per-slot state (look-at, IK, component caches, expression)
    pub slots: [CharSlot; 8],

    // -- Menu references (needed for closing menus) --
    pub preset_menu: Option<&'static BasicMenu<BasicMenuItem>>,
    pub camera_menu: Option<&'static BasicMenu<BasicMenuItem>>,
    pub character_menu: Option<&'static BasicMenu<BasicMenuItem>>,
    pub light_menu: Option<&'static BasicMenu<BasicMenuItem>>,
    pub teleport_menu: Option<&'static BasicMenu<BasicMenuItem>>,
    pub expression_menu: Option<&'static BasicMenu<BasicMenuItem>>,

    // -- Zone/time context --
    pub zone: Option<String>,
    pub timezone: i32,
    pub original_timezone: Option<i32>,
}

impl PhotoModeSession {
    pub const fn default() -> Self {
        PhotoModeSession {
            cam: FreeCamState {
                position: Vector3::ZERO,
                euler: Vector3::ZERO,
                fov: 60.0,
            },
            cam_initialized: false,
            cam_original: None,
            cam_last_scene: None,
            cam_move_speed: 2.0,
            sensitivity: 1.0,
            fast_mode: false,
            capture_countdown: 0,
            photograph_sequence: None,
            photograph_mode_sequence: None,
            char_slot: 0,
            char_move_speed: 2.0,
            char_pos: Vector3::ZERO,
            char_rot_y: 0.0,
            char_original_pos: None,
            char_original_rot_y: None,
            slots: [CharSlot::default(); 8],
            preset_menu: None,
            camera_menu: None,
            character_menu: None,
            light_menu: None,
            teleport_menu: None,
            expression_menu: None,
            zone: None,
            timezone: 1,
            original_timezone: None,
        }
    }
}

pub static mut SESSION: PhotoModeSession = PhotoModeSession::default();

// ============================================
// Remaining standalone globals (not part of session)
// ============================================

/// Index of the last successfully loaded somniel scene (for Reset Camera Y-button).
pub static mut LAST_LOADED_SCENE_INDEX: Option<usize> = None;

/// Global frame counter (always increments in Update hook)
pub static mut GLOBAL_FRAME: u32 = 0;

/// Cached scene presets loaded from disk
pub static mut SCENE_PRESETS: Option<ScenePresetFile> = None;

/// Scene being restored (set before starting proc)
pub static mut PENDING_RESTORE_SCENE: Option<ScenePreset> = None;

// ============================================
// Kizuna Photo Mode State
// ============================================

/// All kizuna-specific state grouped into a single struct.
/// Reset entirely on cleanup via `KizunaContext::default()`.
pub struct KizunaContext {
    /// Player position captured before Hide() — used for locator spawn placement.
    pub player_pos: crate::types::Vector3,
    /// Whether kizuna help UI is visible (X toggle).
    pub help_visible: bool,
    /// Whether the player character is visible (toggled via command menu).
    pub map_player_visible: bool,
    /// Whether hub NPCs are visible (toggled via command menu).
    pub map_npcs_visible: bool,
    /// DisposManager — manages character slots.
    pub dispos_manager: *const u8,
    /// Root GameObject for photo spot locators.
    pub spot_root: *const u8,
    /// Fake PhotographSpotData (used during init → SetUp).
    pub spot_data: *const u8,
    /// PhotographAllMenuContent UI prefab instance.
    pub all_menu_content: *const u8,
    /// GCHandle for dispos_manager.
    pub gc_dispos_manager: GcHandle,
    /// GCHandle for spot_data.
    pub gc_spot_data: GcHandle,
    /// GCHandle for all_menu_content.
    pub gc_all_menu_content: GcHandle,
    /// GCHandle for TopSequence singleton.
    pub gc_top_sequence: GcHandle,
    /// Whether DisposManager is fully initialized and ready.
    pub photo_ready: bool,
    /// Frame counter for async resource loading during init.
    pub photo_init_frame: u32,
    /// HubSequence pointer — for hub UI show/hide.
    pub hub_sequence: *const u8,
    /// Suspend proc bound to HubSequence — parent for kizuna menus.
    pub suspend_proc: *const u8,
    /// Flag controlling the suspend proc's wait loop.
    pub suspend_active: bool,
    /// Whether static resources have been loaded this session.
    pub resources_loaded: bool,
    /// Saved camera state before opening locator preview menu (restore on B-cancel).
    pub saved_cam_for_preview: Option<FreeCamState>,
    /// Cached locator points discovered from HubGroup children.
    pub locators: Vec<LocatorPoint>,
    /// Current locator index for cycling.
    pub locator_index: usize,
    /// Index of the last loaded kizuna scene (for scene list menu highlighting).
    pub last_loaded_scene_index: Option<usize>,
}

impl KizunaContext {
    pub const fn default() -> Self {
        KizunaContext {
            player_pos: crate::types::Vector3 { x: 0.0, y: 0.0, z: 0.0 },
            help_visible: true,
            map_player_visible: false,
            map_npcs_visible: false,
            dispos_manager: std::ptr::null(),
            spot_root: std::ptr::null(),
            spot_data: std::ptr::null(),
            all_menu_content: std::ptr::null(),
            gc_dispos_manager: GcHandle::empty(),
            gc_spot_data: GcHandle::empty(),
            gc_all_menu_content: GcHandle::empty(),
            gc_top_sequence: GcHandle::empty(),
            photo_ready: false,
            photo_init_frame: 0,
            hub_sequence: std::ptr::null(),
            suspend_proc: std::ptr::null(),
            suspend_active: false,
            resources_loaded: false,
            saved_cam_for_preview: None,
            locators: Vec::new(),
            locator_index: 0,
            last_loaded_scene_index: None,
        }
    }
}

pub static mut KIZUNA: KizunaContext = KizunaContext::default();

// ============================================
// Locator Point (used by KizunaContext.locators)
// ============================================

/// A cached locator position + rotation for quick teleporting.
#[derive(Clone, Copy, Debug)]
pub struct LocatorPoint {
    pub position: crate::types::Vector3,
    pub euler_y: f32,
    pub name_hash: u32, // cheap identifier for logging
}

// ============================================
// Photo Spot State
// ============================================

/// Cached list of photo spot names for the current zone.
/// Protected by Mutex to prevent heap corruption from unsynchronized drops.
pub static KIZUNA_SPOT_NAMES: LazyLock<Mutex<Vec<String>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// Cached loaded photo spots (parallel to KIZUNA_SPOT_NAMES).
/// Pre-loaded when menu opens to avoid disk I/O in callbacks.
pub static KIZUNA_LOADED_SPOTS: LazyLock<Mutex<Vec<Option<crate::types::PhotoSpot>>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// Pending photo spot to apply via proc (camera already applied, waiting for positions).
pub static KIZUNA_PENDING_SPOT_APPLY: LazyLock<Mutex<Option<crate::types::PhotoSpot>>> =
    LazyLock::new(|| Mutex::new(None));

// ============================================
// Kizuna Scene Preset State
// ============================================

/// Cached list of kizuna scene names for the current zone.
pub static KIZUNA_SCENE_NAMES: LazyLock<Mutex<Vec<String>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// Cached loaded kizuna scenes (parallel to KIZUNA_SCENE_NAMES).
pub static KIZUNA_LOADED_SCENES: LazyLock<Mutex<Vec<Option<crate::types::ScenePreset>>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
