//! FFI bindings for Unity and game functions
//! Centralized bindings for all external functions used by PhotoMode+

use unity::prelude::*;
use engage::menu::BasicMenuContent;
use engage::hub::hubsequence::HubSequence;
use crate::types::Vector3;

// ============================================
// Unity Engine Bindings
// ============================================

#[unity::from_offset("UnityEngine", "Camera", "get_main")]
pub fn camera_get_main(method_info: OptionalMethod) -> *const u8;

#[unity::from_offset("UnityEngine", "Camera", "set_fieldOfView")]
pub fn camera_set_fov(this: *const u8, value: f32, method_info: OptionalMethod);

#[unity::from_offset("UnityEngine", "Camera", "get_fieldOfView")]
pub fn camera_get_fov(this: *const u8, method_info: OptionalMethod) -> f32;

#[unity::from_offset("UnityEngine", "Component", "get_transform")]
pub fn component_get_transform(this: *const u8, method_info: OptionalMethod) -> *const u8;

#[unity::from_offset("UnityEngine", "Transform", "get_position")]
pub fn transform_get_position(this: *const u8, method_info: OptionalMethod) -> Vector3;

#[unity::from_offset("UnityEngine", "Transform", "set_position")]
pub fn transform_set_position(this: *const u8, value: Vector3, method_info: OptionalMethod);

#[unity::from_offset("UnityEngine", "Transform", "get_eulerAngles")]
pub fn transform_get_euler(this: *const u8, method_info: OptionalMethod) -> Vector3;

#[unity::from_offset("UnityEngine", "Transform", "set_eulerAngles")]
pub fn transform_set_euler(this: *const u8, value: Vector3, method_info: OptionalMethod);

#[unity::from_offset("UnityEngine", "Time", "get_deltaTime")]
pub fn time_get_delta(method_info: OptionalMethod) -> f32;

#[unity::from_offset("UnityEngine", "Object", "get_name")]
pub fn object_get_name(this: *const u8, method_info: OptionalMethod) -> Option<&'static Il2CppString>;

#[unity::from_offset("UnityEngine", "GameObject", "GetComponent")]
pub fn gameobject_get_component(this: *const u8, component_type: *const u8, method_info: OptionalMethod) -> *const u8;

// ============================================
// BasicMenu Bindings
// ============================================

/// BasicMenuContent::Create - creates menu content with default WdwCommon prefab
#[skyline::from_offset(0x24622f0)]
pub fn basic_menu_content_create(method_info: OptionalMethod) -> Option<&'static BasicMenuContent>;

/// BasicMenu::SetSelectIndex - sets the selected menu item index
#[skyline::from_offset(0x245CE90)]
pub fn basic_menu_set_select_index(this: &engage::menu::BasicMenu<engage::menu::BasicMenuItem>, select_index: i32, method_info: OptionalMethod);

// ============================================
// TitleBar Bindings
// ============================================

#[skyline::from_offset(0x21ecaf0)]
pub fn titlebar_get_instance(method_info: OptionalMethod) -> *const u8;

#[skyline::from_offset(0x21edef0)]
pub fn titlebar_open_header(
    this: *const u8,
    title: &Il2CppString,
    title_help: &Il2CppString,
    key_help_id: *const u8,
    method_info: OptionalMethod,
) -> bool;

#[skyline::from_offset(0x21ef1d0)]
pub fn titlebar_close_header(this: *const u8, method_info: OptionalMethod);

// ============================================
// Software Keyboard Bindings
// ============================================

#[skyline::from_offset(0x1fde850)]
pub fn software_keyboard_create_bind(
    parent: *const u8,
    max_length: i32,
    initial_text: &Il2CppString,
    header_text: &Il2CppString,
    sub_text: &Il2CppString,
    preset: i32,
    callback: *const u8,
    method_info: OptionalMethod,
);

#[skyline::from_offset(0x1fdea50)]
pub fn software_keyboard_get_result(method_info: OptionalMethod) -> Option<&'static Il2CppString>;

// ============================================
// GameObject / Object Finding
// ============================================

#[skyline::from_offset(0x2c4f190)]
pub fn gameobject_find(name: &Il2CppString, method_info: OptionalMethod) -> *const u8;

/// App.Ut.FindChildGameObject - find child GameObject by name
#[skyline::from_offset(0x1c5f9a0)]
pub fn find_child_game_object(parent: *const u8, child_name: &Il2CppString, method_info: OptionalMethod) -> *const u8;

#[skyline::from_offset(0x32efd10)]
pub fn find_object_of_type(component_type: *const u8, include_inactive: bool, method_info: OptionalMethod) -> *const u8;

// ============================================
// Time of Day / Hub Environment Bindings
// ============================================

/// HubVariable.GetTimezoneType - get current timezone (0-3)
#[skyline::from_offset(0x2a5a030)]
pub fn hub_variable_get_timezone_type(method_info: OptionalMethod) -> i32;

/// HubVariable.SetTimezone - set timezone in save data
#[skyline::from_offset(0x2a707d0)]
pub fn hub_variable_set_timezone(timezone_type: i32, method_info: OptionalMethod);

/// HubEnv.Apply - apply lighting/fog/LUT for timezone
#[skyline::from_offset(0x2d895d0)]
pub fn hub_env_apply(this: *const u8, timezone_type: i32, method_info: OptionalMethod);

/// HubEnvSub.PushParams - toggle Morning/Day/Evening/Night GameObjects (stars, etc)
#[skyline::from_offset(0x2d8ac70)]
pub fn hub_env_sub_push_params(this: *const u8, timezone_type: i32, method_info: OptionalMethod);

/// CustomRP.Settings.SetLutMode - set color grading LUT
#[skyline::from_offset(0x21a8760)]
pub fn custom_rp_set_lut_mode(mode: i32, method_info: OptionalMethod);

/// HubVariable.GetCurrentSceneName - get current hub scene name
#[skyline::from_offset(0x2a71860)]
pub fn hub_variable_get_current_scene_name(method_info: OptionalMethod) -> Option<&'static Il2CppString>;

/// HubSequence.PlayBgm_Hub - play the Hub BGM based on current timezone
#[skyline::from_offset(0x23f4660)]
pub fn hub_sequence_play_bgm_hub(this: &HubSequence, fade_speed_type: i32, method_info: OptionalMethod);

// ============================================
// Coroutine Support
// ============================================

/// MonoBehaviour.StartCoroutine(IEnumerator) - starts a coroutine
#[skyline::from_offset(0x32ed540)]
pub fn monobehaviour_start_coroutine(
    this: *const u8,
    routine: *const u8,
    method_info: OptionalMethod,
) -> *const u8;

/// HubEnv.Load - returns IEnumerator coroutine for loading environment
#[skyline::from_offset(0x2d89530)]
pub fn hub_env_load(
    this: *const u8,
    scene_name: &Il2CppString,
    timezone_type: i32,
    method_info: OptionalMethod,
) -> *const u8;

// ============================================
// Framework Singleton (for StartCoroutine)
// ============================================

/// Framework singleton - the game's main MonoBehaviour, always active.
/// Used as a target for StartCoroutine since it's guaranteed to have a valid native object.
/// The game itself uses Framework for PhotographCoroutine in Tick.
#[unity::class("App", "Framework")]
pub struct Framework {}

impl Framework {
    /// Get the Framework singleton instance using class-walking pattern.
    /// Same approach as GameConfig — walks to SingletonMonoBehaviour<Framework> parent
    /// to find get_Instance with the correct MethodInfo for generic resolution.
    pub fn get_instance() -> Option<&'static Self> {
        let class = Self::class();
        let parent_class = &*class._1.parent;
        let method = parent_class.get_methods().iter()
            .find(|m| m.get_name() == Some(String::from("get_Instance")))?;

        let get_instance = unsafe {
            std::mem::transmute::<_, extern "C" fn(&unity::il2cpp::method::MethodInfo) -> Option<&'static Framework>>(
                method.method_ptr
            )
        };
        get_instance(method)
    }
}

// ============================================
// GameConfig - Camera Invert Settings
// ============================================

/// GameConfig singleton for reading player's camera preferences
/// Offsets from dump.cs: HubCameraReverseHorizontal=0x3E, HubCameraReverseVertical=0x3F
#[unity::class("App", "GameConfig")]
pub struct GameConfig {}

impl GameConfig {
    /// Get the singleton instance (follows SingletonClass<T> pattern)
    pub fn get_instance() -> Option<&'static Self> {
        let class = Self::class();
        // Walk up to SingletonClass<GameConfig> parent to find get_Instance method
        let parent_class = &*class._1.parent;
        let method = parent_class.get_methods().iter()
            .find(|m| m.get_name() == Some(String::from("get_Instance")))?;

        let get_instance = unsafe {
            std::mem::transmute::<_, extern "C" fn(&unity::il2cpp::method::MethodInfo) -> Option<&'static GameConfig>>(
                method.method_ptr
            )
        };
        get_instance(method)
    }

    /// Read HubCameraReverseHorizontal (offset 0x3E)
    pub fn get_hub_camera_reverse_horizontal(&self) -> bool {
        unsafe {
            let ptr = self as *const _ as *const u8;
            *ptr.add(0x3E) != 0
        }
    }

    /// Read HubCameraReverseVertical (offset 0x3F)
    pub fn get_hub_camera_reverse_vertical(&self) -> bool {
        unsafe {
            let ptr = self as *const _ as *const u8;
            *ptr.add(0x3F) != 0
        }
    }
}

/// Helper to get camera invert settings from GameConfig
/// Returns (invert_horizontal, invert_vertical)
pub fn get_camera_invert_settings() -> (bool, bool) {
    if let Some(config) = GameConfig::get_instance() {
        (
            config.get_hub_camera_reverse_horizontal(),
            config.get_hub_camera_reverse_vertical(),
        )
    } else {
        // Fallback defaults if GameConfig not available
        (false, false)
    }
}

// ============================================
// Key Help Bindings
// ============================================

/// KeyHelp.Clear - clears all key help entries
#[skyline::from_offset(0x1bd9320)]
pub fn key_help_clear(method_info: OptionalMethod);

/// KeyHelp.Add - adds a key help group by KHID string
#[skyline::from_offset(0x1bd9250)]
pub fn key_help_add(key_help_id: &Il2CppString, method_info: OptionalMethod);

/// KeyHelp.SetVisible - shows/hides key help bar
#[skyline::from_offset(0x1bd90a0)]
pub fn key_help_set_visible(visible: bool, method_info: OptionalMethod);

// ============================================
// Photograph Mode Bindings
// ============================================

/// PhotographAllMenuContent.SetCameraKeyHelpIsVisible - show/hide photo mode camera controls
/// This hides the hardcoded photo mode key help UI to allow custom key help to show
#[skyline::from_offset(0x2687DF0)]
pub fn photograph_set_camera_key_help_visible(this: *const u8, is_visible: bool, method_info: OptionalMethod);

/// Unity GameObject.SetActive - sets active state of a GameObject
#[unity::from_offset("UnityEngine", "GameObject", "SetActive")]
pub fn gameobject_set_active(this: *const u8, value: bool, method_info: OptionalMethod);

// ============================================
// BasicDialog Bindings (for single-button dialogs)
// ============================================

/// BasicDialog.CreateBasicDialogBind - creates a dialog with a custom list of menu items
/// Can be used for single-button (OK) dialogs instead of YesNoDialog
#[skyline::from_offset(0x2454120)]
pub fn basic_dialog_create_bind(
    super_proc: *const u8,
    menu_item_list: &unity::system::List<engage::menu::BasicMenuItem>,
    method_info: OptionalMethod,
) -> *const u8;

/// BasicDialog.SetText - sets the message text for a BasicDialog
#[skyline::from_offset(0x2453D90)]
pub fn basic_dialog_set_text(
    this: *const u8,
    text: &Il2CppString,
    method_info: OptionalMethod,
);


// ============================================
// Photo Mode Exit Bindings
// ============================================

/// GameSound.PostEvent - play a sound effect by name
#[skyline::from_offset(0x2272fd0)]
pub fn game_sound_post_event(event_name: &unity::prelude::Il2CppString, character: *const u8, method_info: OptionalMethod);

// ============================================
// Custom Tick Rewrite Bindings
// ============================================

/// ProcInst.Next - advance to next state in the state machine
#[skyline::from_offset(0x281d9a0)]
pub fn proc_inst_next(this: *const u8, method_info: OptionalMethod);

/// ProcInst.Bind - bind to current state (game calls this after Next during photo capture)
#[skyline::from_offset(0x281f2d0)]
pub fn proc_inst_bind(this: *const u8, method_info: OptionalMethod);

/// PhotographDisposManager.ChangeIsLookAtCamera - toggle look-at-camera for all characters
#[skyline::from_offset(0x268ffe0)]
pub fn photograph_dispos_manager_change_is_look_at_camera(this: *const u8, method_info: OptionalMethod);

/// PhotographModeSequence.PhotographCoroutine - creates and returns the photo capture coroutine
#[skyline::from_offset(0x2694830)]
pub fn photograph_mode_sequence_photograph_coroutine(this: *const u8, method_info: OptionalMethod) -> *const u8;
