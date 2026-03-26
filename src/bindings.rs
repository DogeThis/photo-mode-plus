//! FFI bindings for Unity and game functions
//! Centralized bindings for all external functions used by PhotoMode+

use unity::prelude::*;
use engage::menu::BasicMenuContent;
use engage::hub::hubsequence::HubSequence;
use crate::types::Vector3;

// ============================================
// IL2CPP GC Write Barrier
// ============================================

/// IL2CPP GC write barrier. Must be called after writing a managed object reference
/// into a managed object's field using raw pointer arithmetic.
/// `field_addr` is the address of the field that was just written.
///
/// Without this, the generational GC doesn't know the field was updated and may
/// collect the referenced object during a minor collection.
#[skyline::from_offset(0x471450)]
pub fn gc_write_barrier(field_addr: *const u8);

/// Write a managed reference into a managed object field with GC barrier.
/// Use this instead of raw pointer writes for any managed→managed reference.
#[inline(always)]
pub unsafe fn write_managed_field(obj: *const u8, offset: usize, value: *const u8) {
    let field = obj.add(offset) as *mut *const u8;
    *field = value;
    gc_write_barrier(field as *const u8);
}

// ============================================
// IL2CPP GCHandle
// ============================================

/// GCHandle.Alloc(obj) — allocate a Normal GC handle (strong root).
/// Returns an i32 handle that keeps the object alive until freed.
/// GCHandleType: 0=Weak, 1=WeakTrackResurrection, 2=Normal, 3=Pinned
#[skyline::from_offset(0x3815c10)]
pub fn gc_handle_alloc(obj: *const u8, handle_type: i32, method_info: OptionalMethod) -> i32;

/// GCHandle.FreeHandle(handle) — release a GC handle.
/// After this call the handle no longer roots the object.
#[skyline::from_offset(0x3815cd0)]
pub fn gc_handle_free(handle: i32, method_info: OptionalMethod);

// ============================================
// ProcInst — detect bound/suspended state
// ============================================

/// Check if HubSequence is bound (suspended by a child proc — menu, talk, etc).
/// Reads ProcInst.m_Suspend (offset 0x5C) — the game's ref-counted suspension counter.
/// Incremented by CreateBind (any menu, NPC talk, arena, signboard, etc),
/// decremented by Unbind when the child proc finishes.
/// This is the same check HubSequence.Tick uses to skip all input processing.
pub unsafe fn is_hub_sequence_bound(hub_seq: *const u8) -> bool {
    if hub_seq.is_null() { return false; }
    // m_Suspend at ProcInst+0x5C (inherited by HubSequence)
    let suspend = *(hub_seq.add(0x5C) as *const i32);
    suspend != 0
}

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

/// RenderSettings.get_sun() — returns the scene's main directional Light
#[skyline::from_offset(0x2F82D80)]
pub fn render_settings_get_sun(method_info: OptionalMethod) -> *const u8;

/// Light.get_shadows() → LightShadows (None=0, Hard=1, Soft=2)
#[skyline::from_offset(0x2C54630)]
pub fn light_get_shadows(this: *const u8, method_info: OptionalMethod) -> i32;

/// Light.set_shadows(LightShadows) — None=0, Hard=1, Soft=2
#[skyline::from_offset(0x2C54680)]
pub fn light_set_shadows(this: *const u8, value: i32, method_info: OptionalMethod);

/// Object.GetType() → System.Type
#[skyline::from_offset(0x37DED90)]
pub fn object_get_type(this: *const u8, method_info: OptionalMethod) -> *const u8;

#[unity::from_offset("UnityEngine", "Time", "get_deltaTime")]
pub fn time_get_delta(method_info: OptionalMethod) -> f32;

#[unity::from_offset("UnityEngine", "Object", "get_name")]
pub fn object_get_name(this: *const u8, method_info: OptionalMethod) -> Option<&'static Il2CppString>;

#[unity::from_offset("UnityEngine", "GameObject", "GetComponent")]
pub fn gameobject_get_component(this: *const u8, component_type: *const u8, method_info: OptionalMethod) -> *const u8;

#[unity::from_offset("UnityEngine", "GameObject", "get_transform")]
pub fn gameobject_get_transform(this: *const u8, method_info: OptionalMethod) -> *const u8;

// ============================================
// Unity Scene Management Bindings
// ============================================

/// SceneManager.get_sceneCount — number of loaded scenes
#[skyline::from_offset(0x2f8a3d0)]
pub fn scene_manager_get_scene_count(method_info: OptionalMethod) -> i32;

/// SceneManager.GetSceneAt(index) — returns Scene handle (i32)
#[skyline::from_offset(0x2f8a6f0)]
pub fn scene_manager_get_scene_at(index: i32, method_info: OptionalMethod) -> i32;

/// Scene.get_name(&scene) — returns scene name string.
/// Scene is a value type (i32 m_Handle). Instance methods on value types
/// take a POINTER to the struct as `this`, not the value itself.
#[skyline::from_offset(0x2f89ef0)]
pub fn scene_get_name(scene: *const i32, method_info: OptionalMethod) -> Option<&'static Il2CppString>;

// ============================================
// BasicMenu Bindings
// ============================================

/// BasicMenuContent::Create - creates menu content with default WdwCommon prefab
#[skyline::from_offset(0x24622f0)]
pub fn basic_menu_content_create(method_info: OptionalMethod) -> Option<&'static BasicMenuContent>;

/// BasicMenu::SetSelectIndex - sets the selected menu item index
#[skyline::from_offset(0x245CE90)]
pub fn basic_menu_set_select_index(this: &engage::menu::BasicMenu<engage::menu::BasicMenuItem>, select_index: i32, method_info: OptionalMethod);

/// BasicMenu<BasicMenuItem>::SetX — set X position
/// Writes to m_menuContent->m_pos.x; BasicMenuContent::Update dirty-check triggers visual update.
#[skyline::from_offset(0x245E2D0)]
pub fn basic_menu_set_x(this: &engage::menu::BasicMenu<engage::menu::BasicMenuItem>, x: f32, method_info: OptionalMethod);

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

/// GameObject.FindWithTag(string tag) → GameObject
#[skyline::from_offset(0x2c4e480)]
pub fn gameobject_find_with_tag(tag: &Il2CppString, method_info: OptionalMethod) -> *const u8;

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

/// Unity Component.get_gameObject - gets the GameObject a Component is attached to
#[unity::from_offset("UnityEngine", "Component", "get_gameObject")]
pub fn component_get_gameobject(this: *const u8, method_info: OptionalMethod) -> *const u8;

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

/// PhotographModeSequence.PhotographCoroutine - creates and returns the photo capture coroutine
#[skyline::from_offset(0x2694830)]
pub fn photograph_mode_sequence_photograph_coroutine(this: *const u8, method_info: OptionalMethod) -> *const u8;

// ============================================
// Character IK / Joint Bindings
// ============================================

/// Combat.Character.get_IKFoot — returns CharacterIKFoot component (cached at _IKFoot offset 0x1B8)
#[skyline::from_offset(0x2AFF660)]
pub fn character_get_ik_foot(this: *const u8, method_info: OptionalMethod) -> *const u8;

/// Combat.CharacterIKFoot.SetActive(bool) — enables/disables foot grounding IK
#[skyline::from_offset(0x27E4C00)]
pub fn character_ik_foot_set_active(this: *const u8, value: bool, method_info: OptionalMethod);

/// Combat.Character.get_Move — returns CharacterMove component (lazy cached at _Move offset 0x138)
/// Must use this getter instead of reading _Move directly, as it may not be cached yet.
#[skyline::from_offset(0x2AFF5D0)]
pub fn character_get_move(this: *const u8, method_info: OptionalMethod) -> *const u8;

/// UnityEngine.Behaviour.set_enabled — enables/disables a MonoBehaviour component
/// When disabled, Unity stops calling Update/LateUpdate on the component.
#[skyline::from_offset(0x2C37650)]
pub fn behaviour_set_enabled(this: *const u8, value: bool, method_info: OptionalMethod);

/// Component.GetComponentInChildren(Type, bool) — finds component in self or children
#[skyline::from_offset(0x2C46610)]
pub fn component_get_component_in_children(
    this: *const u8,
    component_type: *const u8,
    include_inactive: bool,
    method_info: OptionalMethod,
) -> *const u8;

/// RootMotion.FinalIK.GrounderFBBIK.ResetPosition — clears stale pelvis/leg/spine IK offsets.
/// Must be called after re-enabling GrounderFBBIK to prevent stale solver state.
#[skyline::from_offset(0x29728e0)]
pub fn grounder_fbbik_reset_position(this: *const u8, method_info: OptionalMethod);

// ============================================
// Hub Mini Map Bindings
// ============================================

/// HubMiniMap.Hide — calls this.gameObject.SetActive(false)
#[skyline::from_offset(0x28ba290)]
pub fn hub_minimap_hide(this: *const u8, method_info: OptionalMethod);

/// HubMiniMap.Show — calls this.gameObject.SetActive(true)
#[skyline::from_offset(0x28ba270)]
pub fn hub_minimap_show(this: *const u8, method_info: OptionalMethod);

// ============================================
// Hub Player Controller Bindings
// ============================================

/// HubPlayerController.Hide — hides the player character (SetActive false on Character gameObject)
#[skyline::from_offset(0x23e3560)]
pub fn hub_player_controller_hide(this: *const u8, method_info: OptionalMethod);

/// HubPlayerController.Show — shows the player character (SetActive true on Character gameObject)
#[skyline::from_offset(0x23e3600)]
pub fn hub_player_controller_show(this: *const u8, method_info: OptionalMethod);

// ============================================
// Field Photo Mode Bindings (Kizuna Maps)
// ============================================

/// GmapSequence singleton — world map state machine.
/// Inherits: GmapSequence → ProcSceneSequence<GmapSequence> → SingletonProcInst<GmapSequence>
/// Need grandparent walk to find get_Instance (two levels up).
#[unity::class("App", "GmapSequence")]
pub struct GmapSequence {}

impl GmapSequence {
    /// Get the singleton instance using grandparent class-walking pattern.
    /// GmapSequence → ProcSceneSequence → SingletonProcInst (has get_Instance)
    pub fn get_instance() -> Option<&'static Self> {
        let class = Self::class();
        // Walk to ProcSceneSequence<GmapSequence> (parent)
        let parent_class = &*class._1.parent;
        // Walk to SingletonProcInst<GmapSequence> (grandparent)
        let grandparent_class = &*parent_class._1.parent;
        let method = grandparent_class.get_methods().iter()
            .find(|m| m.get_name() == Some(String::from("get_Instance")))?;

        let get_instance = unsafe {
            std::mem::transmute::<_, extern "C" fn(&unity::il2cpp::method::MethodInfo) -> Option<&'static GmapSequence>>(
                method.method_ptr
            )
        };
        get_instance(method)
    }

    /// Read m_NowSpot field (offset 0x88) - the current world map node
    pub fn get_now_spot(&self) -> *const u8 {
        unsafe {
            let ptr = self as *const _ as *const u8;
            *(ptr.add(0x88) as *const *const u8)
        }
    }
}

// ============================================
// ChapterData
// ============================================

/// Opaque ChapterData — fields accessed via offset methods.
#[repr(C)]
pub struct ChapterData {
    pub base: [u8; 0x20],
    pub cid: Option<&'static Il2CppString>,   // 0x20
    pub name: Option<&'static Il2CppString>,  // 0x28
}

impl ChapterData {
    /// Field (offset 0x48) — map scene name string (e.g. "M000")
    pub fn get_field(&self) -> Option<&'static Il2CppString> {
        unsafe {
            let ptr = *((self as *const _ as *const u8).add(0x48) as *const *const Il2CppString);
            if ptr.is_null() { None } else { Some(&*ptr) }
        }
    }

    /// GmapSpot (offset 0x88) — world map spot identifier string
    pub fn get_gmap_spot(&self) -> Option<&'static Il2CppString> {
        unsafe {
            let ptr = *((self as *const _ as *const u8).add(0x88) as *const *const Il2CppString);
            if ptr.is_null() { None } else { Some(&*ptr) }
        }
    }

    /// Get all ChapterData entries via StructData<ChapterData>.GetList().
    pub fn get_list() -> Option<&'static unity::system::List<ChapterData>> {
        unsafe {
            let class = unity::il2cpp::class::Il2CppClass::from_name("App", "ChapterData").ok()?;
            let parent_class = &*class._1.parent;
            let method = parent_class.get_methods().iter()
                .find(|m| m.get_name() == Some(String::from("GetList")))?;

            let get_list = std::mem::transmute::<_, extern "C" fn(
                &unity::il2cpp::method::MethodInfo,
            ) -> Option<&'static unity::system::List<ChapterData>>>(
                method.method_ptr
            );
            get_list(method)
        }
    }
}

/// GmapSpot.get_Chapter() — returns the ChapterData for this spot
#[skyline::from_offset(0x2B3FFA0)]
pub fn gmap_spot_get_chapter(this: *const u8, method_info: OptionalMethod) -> *const ChapterData;

// ============================================
// GameUserData Singleton (for kizuna trigger)
// ============================================

/// GameUserData — holds global game state (sequence, chapter, status flags).
/// Singleton via SingletonClass<T> pattern (parent class-walk, same as GameConfig).
#[unity::class("App", "GameUserData")]
pub struct GameUserData {}

impl GameUserData {
    /// Get the singleton instance (follows SingletonClass<T> pattern)
    pub fn get_instance() -> Option<&'static Self> {
        let class = Self::class();
        let parent_class = &*class._1.parent;
        let method = parent_class.get_methods().iter()
            .find(|m| m.get_name() == Some(String::from("get_Instance")))?;

        let get_instance = unsafe {
            std::mem::transmute::<_, extern "C" fn(&unity::il2cpp::method::MethodInfo) -> Option<&'static GameUserData>>(
                method.method_ptr
            )
        };
        get_instance(method)
    }

    /// Read m_Sequence (offset 0x28). Values: None=0, Hub=4, Kizuna=5, Gmap=6
    pub fn get_sequence(&self) -> i32 {
        unsafe {
            let ptr = self as *const _ as *const u8;
            *(ptr.add(0x28) as *const i32)
        }
    }

    /// Set m_Sequence (offset 0x28). Values: None=0, Hub=4, Kizuna=5, Gmap=6
    pub fn set_sequence(&self, value: i32) {
        unsafe {
            let ptr = self as *const _ as *mut u8;
            *(ptr.add(0x28) as *mut i32) = value;
        }
    }

    /// Get the StatusField reference (offset 0x20) → read m_Value (BitField32 at +0x10)
    pub fn get_status_value(&self) -> i32 {
        unsafe {
            let ptr = self as *const _ as *const u8;
            let status_field = *(ptr.add(0x20) as *const *const u8);
            if status_field.is_null() { return 0; }
            *(status_field.add(0x10) as *const i32)
        }
    }

    /// Set the StatusField m_Value directly
    pub fn set_status_value(&self, value: i32) {
        unsafe {
            let ptr = self as *const _ as *const u8;
            let status_field = *(ptr.add(0x20) as *const *mut u8);
            if status_field.is_null() { return; }
            *(status_field.add(0x10) as *mut i32) = value;
        }
    }

    /// Set a flag on m_Status.m_Value (OR)
    pub fn set_status_flag(&self, flag: i32) {
        let current = self.get_status_value();
        self.set_status_value(current | flag);
    }

    /// Clear a flag on m_Status.m_Value (AND NOT)
    pub fn clear_status_flag(&self, flag: i32) {
        let current = self.get_status_value();
        self.set_status_value(current & !flag);
    }
}

/// EncountMap flag (value 32 = 0x20 in GameUserData.Statuses enum).
/// When set, HubSequence.LoadScript loads generic "encount_kizuna" instead of chapter's ScriptKizuna.
pub const STATUS_ENCOUNT_MAP: i32 = 32;

/// GameUserData.SetChapter — the real game method that writes m_Chapter with GC
/// barrier, updates m_Progress, and calls SetGmapSpot if chapter has a spot string.
#[skyline::from_offset(0x2512E80)]
pub fn game_user_data_set_chapter(this: *const u8, chapter: *const ChapterData, method_info: OptionalMethod);

/// MainSequence.SetJumpSeq — writes label to static field for deferred sequence jump.
/// Label values: Hub=4, Kizuna=7, Gmap=6, etc.
#[skyline::from_offset(0x1EDD4C0)]
pub fn main_sequence_set_jump_seq(label: i32, method_info: OptionalMethod);

/// HubVariable.SetCurrentStartName — sets hub spawn point name.
/// Kizuna passes "" for default spawn.
#[skyline::from_offset(0x2A70EB0)]
pub fn hub_variable_set_current_start_name(start: &Il2CppString, method_info: OptionalMethod);

/// ProcInst.Jump — jump a ProcInst to a label in its descriptor table.
/// Sets m_DescIndex to the descriptor matching the given label.
#[skyline::from_offset(0x281E6F0)]
pub fn procinst_jump(this: *const u8, label: i32, method_info: OptionalMethod);

// ============================================
// Kizuna Photo Mode Bindings
// ============================================

/// PhotographDisposManager.SetUp — initialize manager with spot data and locator root GO.
/// Creates DisposInfo per locator, populates character/pose lists, creates effects.
#[skyline::from_offset(0x268E9A0)]
pub fn dispos_manager_setup(this: *const u8, select_spot: *const u8, current_spot: *const u8, method_info: OptionalMethod);

/// PhotographDisposManager.End — cleanup: destroys weapons on all DisposInfo slots.
#[skyline::from_offset(0x26900F0)]
pub fn dispos_manager_end(this: *const u8, method_info: OptionalMethod);

/// PhotographDisposManager.LoadResource — static: async loads effect prefabs + animator controllers.
#[skyline::from_offset(0x26901F0)]
pub fn dispos_manager_load_resource(method_info: OptionalMethod);

/// PhotographDisposManager.IsLoadingResource — static: returns true while async loads are pending.
#[skyline::from_offset(0x2690620)]
pub fn dispos_manager_is_loading_resource(method_info: OptionalMethod) -> bool;

/// PhotographDisposManager.IsLoadingCharacter — returns true while any slot is loading a character model.
#[skyline::from_offset(0x268EF50)]
pub fn dispos_manager_is_loading_character(this: *const u8, method_info: OptionalMethod) -> bool;

/// PhotographDisposManager.ChangeDispos — cycle to next/prev character slot.
#[skyline::from_offset(0x268FBD0)]
pub fn dispos_manager_change_dispos(this: *const u8, is_trigger: bool, is_next: bool, method_info: OptionalMethod);

/// PhotographDisposManager.RandomDispos — apply random character + pose to current slot.
#[skyline::from_offset(0x268F0B0)]
pub fn dispos_manager_random_dispos(this: *const u8, method_info: OptionalMethod);

/// PhotographDisposManager..ctor — constructor: creates m_DisposInfoList and m_DisposEffectList.
#[skyline::from_offset(0x2690920)]
pub fn dispos_manager_ctor(this: *const u8, method_info: OptionalMethod);

/// GameObject..ctor(string) — create a new empty GameObject with a name.
/// MUST call on an il2cpp_object_new-allocated object.
/// Offset: 0x2c4eed0 (the overload that takes only string name)
#[skyline::from_offset(0x2c4eed0)]
pub fn gameobject_ctor_with_name(this: *const u8, name: &Il2CppString, method_info: OptionalMethod);

/// Transform.SetParent(Transform, bool) — reparent a transform under another.
#[unity::from_offset("UnityEngine", "Transform", "SetParent")]
pub fn transform_set_parent_worldstays(this: *const u8, parent: *const u8, world_position_stays: bool, method_info: OptionalMethod);

/// Transform.get_childCount — number of child transforms.
#[unity::from_offset("UnityEngine", "Transform", "get_childCount")]
pub fn transform_get_child_count(this: *const u8, method_info: OptionalMethod) -> i32;

/// Transform.GetChild(index) — get child transform at index.
#[unity::from_offset("UnityEngine", "Transform", "GetChild")]
pub fn transform_get_child(this: *const u8, index: i32, method_info: OptionalMethod) -> *const u8;

// ============================================
// PhotographAllMenuContent — UI prefab lifecycle
// ============================================

/// PhotographAllMenuContent.LoadResource() — static: async load the UI prefab.
#[skyline::from_offset(0x2687E00)]
pub fn photo_menu_content_load_resource(method_info: OptionalMethod);

/// PhotographAllMenuContent.IsLoadingResource() — static: check if prefab is still loading.
#[skyline::from_offset(0x2687FD0)]
pub fn photo_menu_content_is_loading_resource(method_info: OptionalMethod) -> bool;

/// PhotographAllMenuContent.Create() — static: instantiate prefab under BasicMenuContent canvas.
/// Returns the PhotographAllMenuContent MonoBehaviour component.
#[skyline::from_offset(0x2687A70)]
pub fn photo_menu_content_create(method_info: OptionalMethod) -> *const u8;

// ============================================
// PhotographSelectCharacterMenuContent — character selection UI
// ============================================

/// PhotographSelectCharacterMenuContent.CreateBind(super, allMenuContent, disposManager)
/// Clones "UnitListRoot" from AllMenuContent, creates BasicMenu with character items.
#[skyline::from_offset(0x2696FE0)]
pub fn photo_char_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographSelectPauseMenuContent.CreateBind(super, allMenuContent, disposManager)
#[skyline::from_offset(0x269a5a0)]
pub fn photo_pause_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographEditDisposMenu.ReturnHandler.Invoke(handler, label)
/// Invokes the return handler delegate with a label value.
#[skyline::from_offset(0x2261dc0)]
pub fn edit_dispos_return_handler_invoke(
    handler: *const u8,
    label: i32,
    method_info: OptionalMethod,
);

/// PhotographSelectDisposMenuContent.CreateBind(super, allMenuContent, cameraController, disposManager, returnHandler)
/// Slot selection menu with character portrait icons. Left/Right to pick slot, A to confirm.
/// Clones "WdwAreaSelect" from AllMenuContent, creates PhotographSelectDisposMenu.
#[skyline::from_offset(0x2697fe0)]
pub fn photo_select_dispos_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    camera_controller: *const u8,
    dispos_manager: *const u8,
    return_handler: *const u8,
    method_info: OptionalMethod,
);

/// PhotographEditDisposMenuContent.CreateBind(super, allMenuContent, disposManager, returnHandler)
/// Top-level edit menu: Character, Pose, BodyAcc, FaceAcc, Weapon.
/// Clones "WdwCharacterSelect" from AllMenuContent, creates PhotographEditDisposMenu.
#[skyline::from_offset(0x2692f90)]
pub fn photo_edit_dispos_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    return_handler: *const u8,
    method_info: OptionalMethod,
);

/// PhotographSelectBodyAccMenuContent.CreateBind(super, allMenuContent, disposManager)
#[skyline::from_offset(0x2696180)]
pub fn photo_body_acc_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographSelectFaceAccMenuContent.CreateBind(super, allMenuContent, disposManager)
#[skyline::from_offset(0x2698c40)]
pub fn photo_face_acc_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographSelectWeaponMenuContent.CreateBind(super, allMenuContent, disposManager)
#[skyline::from_offset(0x269c7f0)]
pub fn photo_weapon_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographSelectScarfColorMenuContent.CreateBind(super, allMenuContent, disposManager)
#[skyline::from_offset(0x269b980)]
pub fn photo_scarf_color_menu_content_create_bind(
    super_proc: *const u8,
    all_menu_content: *const u8,
    dispos_manager: *const u8,
    method_info: OptionalMethod,
);

/// PhotographDisposManager.DecisionDispos — commit current dispos selection.
/// Called by real ReturnHandler before opening submenus.
#[skyline::from_offset(0x268f540)]
pub fn dispos_manager_decision_dispos(this: *const u8, method_info: OptionalMethod);

/// PhotographDisposManager.DisposEffectFadeIn — show aura effects at locator positions.
/// isOnlyCurrentDispos=false shows ALL slot effects, true shows only the current slot's.
#[skyline::from_offset(0x268f910)]
pub fn dispos_manager_dispos_effect_fade_in(this: *const u8, is_only_current_dispos: bool, method_info: OptionalMethod);

/// PhotographDisposManager.DisposEffectFadeOut — hide all aura effects.
#[skyline::from_offset(0x268fac0)]
pub fn dispos_manager_dispos_effect_fade_out(this: *const u8, method_info: OptionalMethod);

// ============================================
// PhotographTopSequence Singleton Construction
// ============================================

/// PhotographTopSequence..ctor — creates m_UnitAccDataSetList (List<UnitAccDataSet>),
/// then calls SingletonProcInst<PhotographTopSequence>.ctor → ProcInst.ctor.
/// Does NOT set the singleton static field (that's done by OnSingletonCreate in CreateInternal).
#[skyline::from_offset(0x28099d0)]
pub fn photograph_top_sequence_ctor(this: *const u8, method_info: OptionalMethod);

/// UnitAccDataSet..ctor(Unit) — reads unit's real accessories from m_AccessoryList.
/// Sets Pid, BodyAccData (index 0), FaceAccData (index 2). If body is "AID_無し",
/// replaces with the unit's private dress via AccessoryShopUtility.GetPrivateDressAid.
#[skyline::from_offset(0x22649C0)]
pub fn unit_acc_data_set_ctor(this: *const u8, unit: *const u8, method_info: OptionalMethod);

/// PhotographEditDisposMenu.ReturnHandler..ctor(target, method_info) — delegate constructor.
/// Sets method_ptr from method_info->methodPointer, m_target (with GC write barrier), method.
#[skyline::from_offset(0x2261da0)]
pub fn edit_dispos_return_handler_ctor(this: *const u8, target: *const u8, method_info: *const u8, il2cpp_method: OptionalMethod);

/// PhotographSelectDisposMenu.ReturnHandler..ctor(target, method_info) — delegate constructor.
/// Same pattern as EditDisposMenu.ReturnHandler — barriers m_target internally.
#[skyline::from_offset(0x2264200)]
pub fn select_dispos_return_handler_ctor(this: *const u8, target: *const u8, method_info: *const u8, il2cpp_method: OptionalMethod);

/// PhotographSpotData..ctor — initializes StructData<PhotographSpotData> base.
/// Fields (Name, MID, PauseGroupNameLists, etc.) are normally populated by XML deserializer.
#[skyline::from_offset(0x28096c0)]
pub fn photograph_spot_data_ctor(this: *const u8, method_info: OptionalMethod);

// ============================================
// Animator Bone Access
// ============================================

/// Combat.Character.get_BodyAnimator — returns the body Animator component (cached at offset 0x98)
#[skyline::from_offset(0x2AFF1D0)]
pub fn character_get_body_animator(this: *const u8, method_info: OptionalMethod) -> *const u8;

/// Combat.Character.get_FaceAnimator — returns the face Animator (cached, searched under head joint)
#[skyline::from_offset(0x2B01460)]
pub fn character_get_face_animator(this: *const u8, method_info: OptionalMethod) -> *const u8;

/// Animator.GetBoneTransform(HumanBodyBones) — returns Transform for the given bone.
/// Uses the Animator's internal bone index table (no hierarchy search). Safe to call.
#[skyline::from_offset(0x3EB5B30)]
pub fn animator_get_bone_transform(this: *const u8, human_bone_id: i32, method_info: OptionalMethod) -> *const u8;

/// Animator.Play(string stateName, int layer, float normalizedTime)
/// Plays an animator state by name. Used for face expression overrides.
#[skyline::from_offset(0x3EB56D0)]
pub fn animator_play_state(this: *const u8, state_name: &unity::prelude::Il2CppString, layer: i32, normalized_time: f32, method_info: OptionalMethod);

// ============================================
// Face Thumbnail & UI Image Bindings
// ============================================

/// FaceThumbnail.Get(PersonData) → Sprite (returns face portrait sprite for a character)
#[skyline::from_offset(0x2d52090)]
pub fn face_thumbnail_get_person(person: *const u8, method_info: OptionalMethod) -> *const u8;

/// FaceThumbnail.Get(Unit) → Sprite (returns face portrait sprite for a unit)
#[skyline::from_offset(0x2d51cb0)]
pub fn face_thumbnail_get_unit(unit: *const u8, method_info: OptionalMethod) -> *const u8;

/// FaceThumbnail.Get(GodData) → Sprite (returns face portrait sprite for an emblem/god)
#[skyline::from_offset(0x2d52270)]
pub fn face_thumbnail_get_god(god: *const u8, method_info: OptionalMethod) -> *const u8;

/// Image.set_preserveAspect(bool) — prevents image distortion regardless of RectTransform size
#[skyline::from_offset(0x3bed6f0)]
pub fn image_set_preserve_aspect(this: *const u8, value: bool, method_info: OptionalMethod);

/// LayoutElement.set_preferredWidth(float)
#[skyline::from_offset(0x3bff800)]
pub fn layout_element_set_preferred_width(this: *const u8, value: f32, method_info: OptionalMethod);

/// LayoutElement.set_preferredHeight(float)
#[skyline::from_offset(0x3bff8a0)]
pub fn layout_element_set_preferred_height(this: *const u8, value: f32, method_info: OptionalMethod);

/// LayoutElement.set_flexibleWidth(float) — 0 = don't expand to fill extra space
#[skyline::from_offset(0x3bff940)]
pub fn layout_element_set_flexible_width(this: *const u8, value: f32, method_info: OptionalMethod);

/// LayoutElement.set_flexibleHeight(float) — 0 = don't expand to fill extra space
#[skyline::from_offset(0x3bff9e0)]
pub fn layout_element_set_flexible_height(this: *const u8, value: f32, method_info: OptionalMethod);

/// GameObject.AddComponent(System.Type) → Component
#[skyline::from_offset(0x2c4e830)]
pub fn gameobject_add_component(this: *const u8, component_type: *const u8, method_info: OptionalMethod) -> *const u8;

/// Image.set_sprite(Sprite)
#[skyline::from_offset(0x3becff0)]
pub fn image_set_sprite(this: *const u8, sprite: *const u8, method_info: OptionalMethod);

/// RectTransform.set_sizeDelta_Injected(&Vector2)
#[skyline::from_offset(0x2f7c9d0)]
pub fn rect_transform_set_size_delta(this: *const u8, value: &[f32; 2], method_info: OptionalMethod);

/// RectTransform.set_anchoredPosition_Injected(&Vector2)
#[skyline::from_offset(0x2f7c870)]
pub fn rect_transform_set_anchored_position(this: *const u8, value: &[f32; 2], method_info: OptionalMethod);

/// RectTransform.set_anchorMin_Injected(&Vector2)
#[skyline::from_offset(0x2f7c5b0)]
pub fn rect_transform_set_anchor_min(this: *const u8, value: &[f32; 2], method_info: OptionalMethod);

/// RectTransform.set_anchorMax_Injected(&Vector2)
#[skyline::from_offset(0x2f7c710)]
pub fn rect_transform_set_anchor_max(this: *const u8, value: &[f32; 2], method_info: OptionalMethod);
