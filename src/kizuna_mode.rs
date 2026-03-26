//! Kizuna free camera mode — hub walk-around with free cam, character spawning, and menus.
//!
//! Split from lib.rs: contains all kizuna-specific hooks, menus, and input handling.
//! The kizuna photo system lifecycle (DisposManager, locators, cleanup) lives in kizuna_photo.rs.

use crate::state::{
    SESSION, KIZUNA, KIZUNA_STATE, KizunaState, is_kizuna_blocking_input,
    KizunaTransitionTarget, KizunaTransitionContext, KizunaMenuMode, KizunaReturnTarget,
    KizunaKeyboardPurpose, KizunaKeyboardContext, KizunaDialogPurpose,
    KIZUNA_SPOT_NAMES, KIZUNA_LOADED_SPOTS,
};
use crate::state_machine::ButtonMask;
use crate::state_machine::PhotoState;
use crate::state::PHOTO_STATE;
use crate::bindings::{
    software_keyboard_create_bind, software_keyboard_get_result,
    key_help_set_visible, key_help_clear, key_help_add,
    titlebar_get_instance, titlebar_close_header,
    gameobject_set_active,
    hub_player_controller_hide, hub_player_controller_show,
    hub_minimap_hide, hub_minimap_show,
    behaviour_set_enabled,
};
use crate::camera::{apply_free_cam, init_free_cam, update_free_cam};
use crate::char_control::{read_char1_state, cycle_character_slot};

use engage::{pad::Pad, util::get_instance, mess::Mess};
use unity::prelude::*;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemAttribute, BasicMenuResult};
use engage::proc::{Bindable, ProcInst, ProcBoolMethod};
use engage::proc::desc::ProcDesc;
use engage::dialog::yesno::{YesNoDialog, TwoChoiceDialogMethods, BasicDialogItemYes, BasicDialogItemNo};

// ============================================
// Suspend Proc — binds to HubSequence to block Tick input processing
// ============================================

/// Create and bind a suspend proc to HubSequence.
/// This suspends HubSequence.Tick (via m_Suspend), blocking all normal hub input.
/// The Persistent hook still runs, so our kizuna logic ticks normally.
/// All kizuna menus/keyboards/dialogs bind to this proc (not HubSequence directly)
/// so that m_Child lifecycle detection works correctly.
unsafe fn create_suspend_proc() {
    let hub_seq = KIZUNA.hub_sequence;
    if hub_seq.is_null() { return; }

    let proc_inst = ProcInst::instantiate().unwrap();
    KIZUNA.suspend_active = true;

    let wait_method = ProcBoolMethod::<ProcInst>::new(
        proc_inst,
        proc_suspend_check,
    );
    let descs = vec![
        ProcDesc::wait_while_true(wait_method),
        ProcDesc::end(),
    ];
    let descs_array = Il2CppArray::from_slice(descs).unwrap();
    let parent = &*(hub_seq as *const ProcInst);
    proc_inst.create_bind(parent, descs_array, "KizunaSuspendProc");
    KIZUNA.suspend_proc = proc_inst as *const ProcInst as *const u8;
    println!("[PhotoMode+] Suspend proc created and bound to HubSequence");
}

/// Release the suspend proc — sets flag false so wait_while_true returns false,
/// proc advances to end, unbinds from HubSequence, Tick resumes.
unsafe fn release_suspend_proc() {
    KIZUNA.suspend_active = false;
    KIZUNA.suspend_proc = std::ptr::null();
    println!("[PhotoMode+] Suspend proc released");
}

/// Proc callback: returns true while kizuna should stay active (keeps proc alive).
pub extern "C" fn proc_suspend_check(_proc: &'static mut ProcInst, _method_info: OptionalMethod) -> bool {
    unsafe { KIZUNA.suspend_active }
}

// ============================================
// Hub Helpers
// ============================================

/// Get HubCamera pointer from HubSequence (m_HubCamera at offset 0xD8)
unsafe fn get_hub_camera(hub_seq: &engage::hub::hubsequence::HubSequence) -> *mut u8 {
    let ptr = hub_seq as *const _ as *const u8;
    *(ptr.add(0xD8) as *const *mut u8)
}

/// Disable/enable HubCamera MonoBehaviour so Unity stops calling its Update→Commit
unsafe fn set_hub_camera_enabled(hub_seq: &engage::hub::hubsequence::HubSequence, enabled: bool) {
    let hub_camera = get_hub_camera(hub_seq);
    if !hub_camera.is_null() {
        behaviour_set_enabled(hub_camera, enabled, None);
    }
}

/// Get HubMiniMap pointer from HubSequence (<MiniMap>k__BackingField at 0x130)
unsafe fn get_hub_minimap(hub_seq: &engage::hub::hubsequence::HubSequence) -> *const u8 {
    let ptr = hub_seq as *const _ as *const u8;
    *(ptr.add(0x130) as *const *const u8)
}

/// Get HubPlayerController pointer from HubSequence (m_HubPlayerController at offset 0xD0)
unsafe fn get_hub_player_controller(hub_seq: &engage::hub::hubsequence::HubSequence) -> *const u8 {
    let ptr = hub_seq as *const _ as *const u8;
    *(ptr.add(0xD0) as *const *const u8)
}

/// Hide/show hub overlay UI (minimap, key help) for kizuna free cam
unsafe fn set_hub_ui_visible(hub_seq: &engage::hub::hubsequence::HubSequence, visible: bool) {
    // Minimap — must hide m_root (offset 0x58) which is the actual visual gameObject.
    // HubMiniMap.Hide() only deactivates the component's gameObject (stops Update),
    // but m_root is a separate gameObject that stays visible.
    let minimap = get_hub_minimap(hub_seq);
    if !minimap.is_null() {
        // Hide/show m_root (the visual element that Update controls)
        let m_root = *((minimap as *const u8).add(0x58) as *const *const u8);
        if !m_root.is_null() {
            gameobject_set_active(m_root, visible, None);
        }
        // Also stop/start Update via the component's gameObject
        if visible {
            hub_minimap_show(minimap, None);
        } else {
            hub_minimap_hide(minimap, None);
        }
    } else {
        println!("[PhotoMode+] Warning: HubMiniMap is null");
    }
    // ButtonNavi overlay (offset 0xE0)
    let ptr = hub_seq as *const _ as *const u8;
    let button_navi = *(ptr.add(0xE0) as *const *const u8);
    if !button_navi.is_null() {
        gameobject_set_active(button_navi, visible, None);
    }
    // Key help bar
    key_help_set_visible(visible, None);
}

static mut MINIMAP_HOOK_LOGGED: bool = false;

/// Whether the PhotographTopSequence singleton has been created this kizuna session.
static mut KIZUNA_SINGLETON_CREATED: bool = false;

pub(crate) fn kizuna_singleton_created() -> bool {
    unsafe { KIZUNA_SINGLETON_CREATED }
}
pub(crate) fn set_kizuna_singleton_created(v: bool) {
    unsafe { KIZUNA_SINGLETON_CREATED = v; }
}

/// Get the ProcInst parent for kizuna menus/keyboards/dialogs.
/// Uses the suspend proc (bound to HubSequence) so m_Child lifecycle detection works.
pub(crate) unsafe fn get_kizuna_menu_parent() -> &'static ProcInst {
    &*(KIZUNA.suspend_proc as *const ProcInst)
}

// ============================================
// Kizuna Exit Confirmation Dialog
// ============================================

struct KizunaExitDialog;
impl TwoChoiceDialogMethods for KizunaExitDialog {
    // First choice (top, default) = Exit — confirm exit
    extern "C" fn on_first_choice(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        println!("[PhotoMode+] Exit dialog: Exit confirmed");
        unsafe {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::Exit,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        BasicMenuResult::new().with_close_this(true)
    }

    // Second choice (bottom) = Cancel — return to free cam
    extern "C" fn on_second_choice(_this: &mut BasicDialogItemNo, _method_info: OptionalMethod) -> BasicMenuResult {
        println!("[PhotoMode+] Exit dialog: Cancel");
        BasicMenuResult::new().with_close_this(true)
    }
}

// ============================================
// Kizuna Delete Scene Dialog
// ============================================

struct KizunaDeleteSceneDialog;
impl TwoChoiceDialogMethods for KizunaDeleteSceneDialog {
    // First choice (top) = No (cancel) — cache unchanged, just reopen
    extern "C" fn on_first_choice(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SceneList),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        BasicMenuResult::new().with_close_this(true)
    }

    // Second choice (bottom) = Yes (delete) — must reload from disk
    extern "C" fn on_second_choice(_this: &mut BasicDialogItemNo, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            if let KizunaState::Dialog(KizunaDialogPurpose::DeleteScene(idx)) = KIZUNA_STATE {
                println!("[PhotoMode+] Delete scene confirmed idx={}", idx);
                crate::scenes::delete_kizuna_scene_by_index(idx);
            }
            reopen_kizuna_scene_list();
        }
        BasicMenuResult::new().with_close_this(true)
    }
}

// ============================================
// Kizuna Delete Spot Dialog
// ============================================

struct KizunaDeleteSpotDialog;
impl TwoChoiceDialogMethods for KizunaDeleteSpotDialog {
    // First choice (top) = No (cancel) — cache unchanged, just reopen
    extern "C" fn on_first_choice(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SpotList),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        BasicMenuResult::new().with_close_this(true)
    }

    // Second choice (bottom) = Yes (delete) — must reload from disk
    extern "C" fn on_second_choice(_this: &mut BasicDialogItemNo, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            if let KizunaState::Dialog(KizunaDialogPurpose::DeleteSpot(idx)) = KIZUNA_STATE {
                println!("[PhotoMode+] Delete spot confirmed idx={}", idx);
                crate::scenes::delete_spot_by_index(idx);
            }
            reopen_kizuna_spot_list();
        }
        BasicMenuResult::new().with_close_this(true)
    }
}

// ============================================
// Reopen helpers — repopulate cache + transition to list menu
// ============================================

/// Repopulate kizuna scene cache and transition to reopen the scene list (or FreeCam if empty).
unsafe fn reopen_kizuna_scene_list() {
    let names = crate::scenes::list_kizuna_scenes();
    let loaded: Vec<Option<_>> = names.iter()
        .map(|n| crate::scenes::load_kizuna_scene(n))
        .collect();
    let is_empty = names.is_empty();
    *crate::state::KIZUNA_SCENE_NAMES.lock().unwrap() = names;
    *crate::state::KIZUNA_LOADED_SCENES.lock().unwrap() = loaded;
    if is_empty {
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::FreeCam,
            waiting_for: ButtonMask::A,
            return_to: KizunaReturnTarget::FreeCam,
        });
    } else {
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SceneList),
            waiting_for: ButtonMask::A,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
}

/// Repopulate kizuna spot cache and transition to reopen the spot list (or FreeCam if empty).
unsafe fn reopen_kizuna_spot_list() {
    let names = crate::scenes::list_photo_spots();
    let loaded: Vec<Option<_>> = names.iter()
        .map(|n| crate::scenes::load_photo_spot(n))
        .collect();
    let is_empty = names.is_empty();
    *KIZUNA_SPOT_NAMES.lock().unwrap() = names;
    *KIZUNA_LOADED_SPOTS.lock().unwrap() = loaded;
    if is_empty {
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::FreeCam,
            waiting_for: ButtonMask::A,
            return_to: KizunaReturnTarget::FreeCam,
        });
    } else {
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SpotList),
            waiting_for: ButtonMask::A,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
}

// ============================================
// Time of Day zone allowlist
// ============================================

const TOD_ALLOWED_ZONES: &[&str] = &[
    "Kizuna_MyRoom",
    "Kizuna_Solanel",
];

pub(crate) fn is_tod_allowed() -> bool {
    unsafe {
        SESSION.zone.as_deref()
            .map(|z| TOD_ALLOWED_ZONES.iter().any(|a| *a == z))
            .unwrap_or(false)
    }
}

// ============================================
// Kizuna Command Menu (MINUS button in FreeCam)
// ============================================

// BCall for kizuna menus — transition back to the menu's return target (tick-driven)
pub(crate) extern "C" fn kizuna_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        // BCall fires every frame while B is held. Only act on the first call (Menu state).
        // Once we've set Transition, ignore subsequent calls to avoid overwriting the target.
        let return_to = match &KIZUNA_STATE {
            KizunaState::Menu(ctx) => ctx.return_to,
            _ => return BasicMenuResult::new(),
        };
        let target = match return_to {
            KizunaReturnTarget::FreeCam => KizunaTransitionTarget::FreeCam,
            KizunaReturnTarget::CharacterControl => KizunaTransitionTarget::CharacterControl,
        };
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target,
            waiting_for: ButtonMask::B,
            return_to,
        });
    }
    BasicMenuResult::new()
}

// --- Kizuna Command Menu — unified struct in photo_core.rs ---

/// Set the kizuna command menu reference (called by unified open function in photo_core).
pub(crate) unsafe fn set_kizuna_command_menu(menu: &'static BasicMenu<BasicMenuItem>) {
    KIZUNA_COMMAND_MENU = Some(menu);
}

/// Build attributes for kizuna command items (called by unified PhotoCommandItem).
pub(crate) unsafe fn kizuna_command_build_attr(item_index: i32) -> BasicMenuItemAttribute {
    match item_index {
        1 => {
            if crate::scenes::list_kizuna_scenes().is_empty() {
                BasicMenuItemAttribute::Disable
            } else {
                BasicMenuItemAttribute::Enable
            }
        }
        4 => {
            if crate::state::KIZUNA.locators.is_empty() {
                BasicMenuItemAttribute::Disable
            } else {
                BasicMenuItemAttribute::Enable
            }
        }
        // ToD moved to light menu — no index 8 check needed
        _ => BasicMenuItemAttribute::Enable,
    }
}

/// Handle a kizuna command menu A-press by index (called by unified PhotoCommandItem).
pub(crate) unsafe fn kizuna_command_action(index: i32) -> BasicMenuResult {
    match index {
        0 => {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenSceneSaveKeyboard,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        1 => {
            let names = crate::scenes::list_kizuna_scenes();
            if names.is_empty() {
                return BasicMenuResult::se_miss();
            }
            println!("[PhotoMode+] Load Scene: parsing {} scene files...", names.len());
            let loaded: Vec<Option<_>> = names.iter()
                .map(|name| crate::scenes::load_kizuna_scene(name))
                .collect();
            let valid = loaded.iter().filter(|s| s.is_some()).count();
            println!("[PhotoMode+] Loaded {} scenes ({} valid)", names.len(), valid);
            *crate::state::KIZUNA_SCENE_NAMES.lock().unwrap() = names;
            *crate::state::KIZUNA_LOADED_SCENES.lock().unwrap() = loaded;
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SceneList),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        2 => {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenSpotSaveKeyboard,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        3 => {
            let names = crate::scenes::list_photo_spots();
            if names.is_empty() {
                println!("[PhotoMode+] No photo spots saved for this zone");
                return BasicMenuResult::se_miss();
            }
            println!("[PhotoMode+] Load Spot: parsing {} spot files...", names.len());
            let loaded: Vec<Option<_>> = names.iter()
                .map(|name| crate::scenes::load_photo_spot(name))
                .collect();
            let valid = loaded.iter().filter(|s| s.is_some()).count();
            println!("[PhotoMode+] Loaded {} spots ({} valid)", names.len(), valid);
            *KIZUNA_SPOT_NAMES.lock().unwrap() = names;
            *KIZUNA_LOADED_SPOTS.lock().unwrap() = loaded;
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SpotList),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        4 => {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::Locator),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        5 => {
            toggle_map_player();
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::FreeCam,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        6 => {
            toggle_map_npcs();
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::FreeCam,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        7 => {
            crate::char_control::teleport_all_to_camera();
            crate::char_control::show_slot_highlight();
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::FreeCam,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        8 => {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenExitDialog,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        _ => {}
    }
    BasicMenuResult::new()
}

/// Toggle player character visibility in kizuna mode.
unsafe fn toggle_map_player() {
    let visible = !crate::state::KIZUNA.map_player_visible;
    let hub_seq = &*(KIZUNA.hub_sequence as *const engage::hub::hubsequence::HubSequence);
    let pc = get_hub_player_controller(hub_seq);
    if !pc.is_null() {
        if visible {
            hub_player_controller_show(pc, None);
        } else {
            hub_player_controller_hide(pc, None);
        }
    }
    crate::state::KIZUNA.map_player_visible = visible;
    println!("[PhotoMode+] Player {}", if visible { "shown" } else { "hidden" });
}

/// Toggle hub NPC visibility in kizuna mode.
/// NPCs are children of HubLocatorGroup.ActiveGroupRoot — toggling the root
/// shows/hides all of them at once.
unsafe fn toggle_map_npcs() {
    let visible = !crate::state::KIZUNA.map_npcs_visible;
    // HubSequence + 0xC8 = m_HubLocatorGroup
    // HubLocatorGroup + 0x10 = ActiveGroupRoot (GameObject)
    let hub_ptr = KIZUNA.hub_sequence;
    let locator_group = *(hub_ptr.add(0xC8) as *const *const u8);
    if !locator_group.is_null() {
        let active_group_root = *(locator_group.add(0x10) as *const *const u8);
        if !active_group_root.is_null() {
            gameobject_set_active(active_group_root, visible, None);
        }
    }
    crate::state::KIZUNA.map_npcs_visible = visible;
    println!("[PhotoMode+] Map NPCs {}", if visible { "shown" } else { "hidden" });
}

// Kizuna list menus (locator, spot, scene) extracted to kizuna_menus.rs

/// Open the kizuna command menu — delegates to unified version in photo_core.rs.
unsafe fn open_kizuna_command_menu(return_to: KizunaReturnTarget) {
    crate::photo_core::open_command_menu_with_return(return_to);
}

// patch_kizuna_camera_vtable + open_kizuna_camera_menu — unified in camera_control.rs

// ============================================
// Kizuna Light Control — unified struct now in light_control.rs
// ============================================

// ============================================
// Kizuna Character Control (L3 two-stage)
// ============================================

/// Enter direct character placement mode (stage 1).
/// Sticks move/rotate the selected character. L3 opens the precision menu (stage 2).
pub(crate) unsafe fn enter_kizuna_char_control() {
    if !KIZUNA.photo_ready || crate::state::KIZUNA.dispos_manager.is_null() {
        println!("[PhotoMode+] Cannot enter char control: kizuna photo not ready");
        return;
    }
    // Keep the last-edited slot across FreeCam ↔ CharacterControl transitions.
    // SESSION.char_slot is only reset to 0 on full cleanup (cleanup_kizuna_photo).
    read_char1_state();
    SESSION.char_original_pos = Some(SESSION.char_pos);
    SESSION.char_original_rot_y = Some(SESSION.char_rot_y);
    KIZUNA_STATE = KizunaState::CharacterControl;
    transition_kizuna_ui();
    crate::char_control::show_slot_highlight();
    println!("[PhotoMode+] Kizuna character control ON (slot {})", SESSION.char_slot);
}

/// Cycle character slot in kizuna direct control mode (no menu to rebuild).
pub(crate) unsafe fn cycle_char_slot_kizuna(forward: bool) {
    if cycle_character_slot(forward) {
        crate::update_character_control_titlebar();
        crate::char_control::show_slot_highlight();
        println!("[PhotoMode+] Char control: switched to slot {}", SESSION.char_slot);
    }
}

/// Handle L + D-pad/stick left/right to shift kizuna menu position.
pub(crate) unsafe fn handle_kizuna_menu_dpad_position(pad: &Pad) {
    use crate::buttons::MENU_SHIFT_MODIFIER;
    if !MENU_SHIFT_MODIFIER.held(pad) { return; }

    let (lx, _) = crate::input::get_left_stick(pad);
    let (rx, _) = crate::input::get_right_stick(pad);
    let stick_x = if lx.abs() > rx.abs() { lx } else { rx };

    let npad_ptr = &pad.npad_state as *const _ as *const u8;
    let buttons = *(npad_ptr.add(0x08) as *const u64);
    let old_ptr = &pad.old_buttons as *const _ as *const u8;
    let old_buttons = *(old_ptr as *const u64);
    if let Some(x) = crate::input::compute_menu_offset_shift(buttons, old_buttons, stick_x) {
        for slot in all_kizuna_menus() {
            if let Some(menu) = *slot {
                crate::bindings::basic_menu_set_x(menu, x, None);
            }
        }
    }
}

// --- Kizuna Character Control Menu — unified struct now in char_control.rs ---

// ============================================
// Kizuna Teleport Menu — unified struct now in char_control.rs
// ============================================

// ============================================
// Kizuna Expression Menu — unified struct now in char_control.rs
// ============================================

static mut KIZUNA_COMMAND_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;

// ============================================
// State Transition Helpers
// ============================================

/// Update titlebar and keyhelp based on current KIZUNA_STATE.
/// Called on every state transition that opens/closes menus.
pub(crate) unsafe fn transition_kizuna_ui() {
    match &KIZUNA_STATE {
        KizunaState::FreeCam => {
            let titlebar = titlebar_get_instance(None);
            if !titlebar.is_null() {
                titlebar_close_header(titlebar, None);
            }
            crate::hide_titlebar_face_icon();
            crate::show_keyhelp(crate::types::MenuMode::None);
            // Respect X toggle: if user had hidden help, keep it hidden
            key_help_set_visible(KIZUNA.help_visible, None);
        }
        KizunaState::CharacterControl => {
            let help_mid = if SESSION.fast_mode { "MID_PFC_HELP_CHR_CTRL_FAST" } else { "MID_PFC_HELP_CHR_CTRL" };
            crate::SLOT_TITLEBAR = ("", help_mid);
            crate::update_character_control_titlebar();
            crate::show_keyhelp(crate::types::MenuMode::None);
            // Respect X toggle
            key_help_set_visible(KIZUNA.help_visible, None);
        }
        KizunaState::Menu(ctx) => {
            match ctx.mode {
                KizunaMenuMode::Camera => {
                    crate::open_titlebar("MID_PFC_TITLE_CAM_CTRL", "MID_PFC_HELP_ADJUST");
                    crate::show_keyhelp(crate::types::MenuMode::CameraControl);
                }
                KizunaMenuMode::CharControl => {
                    crate::SLOT_TITLEBAR = ("", "MID_PFC_HELP_CHR_ADJ");
                    crate::open_titlebar_with_slot("", "MID_PFC_HELP_CHR_ADJ");
                    crate::show_keyhelp(crate::types::MenuMode::CharacterControl);
                }
                KizunaMenuMode::Light => {
                    crate::open_titlebar("MID_PFC_TITLE_LIGHT_CTRL", "MID_PFC_HELP_LIGHT");
                    crate::show_keyhelp(crate::types::MenuMode::LightControl);
                }
                KizunaMenuMode::SpotList | KizunaMenuMode::SceneList => {
                    crate::open_titlebar("MID_PFC_TITLE_PHOTO_CMD", "MID_PFC_HELP_LOAD");
                    crate::show_keyhelp(crate::types::MenuMode::PhotoCommand);
                }
                KizunaMenuMode::TimeOfDay => {
                    crate::open_titlebar("MID_PFC_TITLE_TOD", "MID_PFC_HELP_TOD");
                    crate::show_keyhelp(crate::types::MenuMode::PhotoCommand);
                }
                KizunaMenuMode::Command | KizunaMenuMode::Locator => {
                    crate::open_titlebar("MID_PFC_TITLE_PHOTO_CMD", "MID_PFC_HELP_SELECT");
                    crate::show_keyhelp(crate::types::MenuMode::PhotoCommand);
                }
            }
        }
        // Keyboard, Dialog, SpotApply, Transition — no UI change
        _ => {}
    }
}

/// All kizuna menu statics — single source of truth.
/// Add new menus here; close/clear/dpad-shift all use this.
unsafe fn all_kizuna_menus() -> [&'static mut Option<&'static BasicMenu<BasicMenuItem>>; 10] {
    [
        &mut KIZUNA_COMMAND_MENU,
        &mut crate::state::SESSION.camera_menu,
        &mut crate::state::SESSION.character_menu,
        &mut crate::kizuna_menus::KIZUNA_SPOT_LIST_MENU,
        &mut crate::kizuna_menus::KIZUNA_SCENE_LIST_MENU,
        &mut crate::kizuna_menus::KIZUNA_LOCATOR_MENU,
        &mut crate::kizuna_menus::KIZUNA_TOD_MENU,
        &mut crate::state::SESSION.teleport_menu,
        &mut crate::state::SESSION.expression_menu,
        &mut SESSION.light_menu,
    ]
}

/// Close all kizuna menus and titlebar.
unsafe fn close_kizuna_menus() {
    for slot in all_kizuna_menus() {
        if let Some(menu) = slot.take() { menu.close_anime_all(); }
    }
    let titlebar = titlebar_get_instance(None);
    if !titlebar.is_null() {
        titlebar_close_header(titlebar, None);
    }
    crate::hide_titlebar_face_icon();
}

/// Complete a kizuna transition after buttons are released.
/// Closes menus, dispatches to the target action. Parallel to somniel's complete_transition().
unsafe fn complete_kizuna_transition(
    ctx: KizunaTransitionContext,
    hub_seq: &engage::hub::hubsequence::HubSequence,
) {
    close_kizuna_menus();

    match ctx.target {
        KizunaTransitionTarget::Walking => {
            perform_kizuna_exit(hub_seq);
        }
        KizunaTransitionTarget::FreeCam => {
            return_to_state(KizunaReturnTarget::FreeCam);
        }
        KizunaTransitionTarget::CharacterControl => {
            return_to_state(KizunaReturnTarget::CharacterControl);
        }
        KizunaTransitionTarget::OpenMenu(mode) => {
            // Reset to base state so is_kizuna_menu_active() is false
            // (menu openers check this guard). Each open sets the real state.
            return_to_state(ctx.return_to);
            match mode {
                KizunaMenuMode::Locator => crate::kizuna_menus::open_kizuna_locator_menu(ctx.return_to),
                KizunaMenuMode::SpotList => crate::kizuna_menus::open_kizuna_spot_list_menu(ctx.return_to),
                KizunaMenuMode::Camera => crate::camera_control::open_camera_menu_with_return(ctx.return_to),
                KizunaMenuMode::CharControl => crate::char_control::open_char_control_menu(),
                KizunaMenuMode::SceneList => crate::kizuna_menus::open_kizuna_scene_list_menu(ctx.return_to),
                KizunaMenuMode::Command => open_kizuna_command_menu(ctx.return_to),
                KizunaMenuMode::Light => crate::light_control::open_light_menu(),
                KizunaMenuMode::TimeOfDay => crate::kizuna_menus::open_kizuna_tod_menu(ctx.return_to),
            }
        }
        KizunaTransitionTarget::OpenSceneSaveKeyboard => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            software_keyboard_create_bind(
                parent, 64, "".into(), Mess::get("MID_PFC_KB_SCENE_NAME"), "".into(),
                0, std::ptr::null(), None,
            );
            KIZUNA_STATE = KizunaState::Keyboard(KizunaKeyboardContext::new(
                KizunaKeyboardPurpose::SceneName, ctx.return_to,
            ));
            println!("[PhotoMode+] Keyboard opened for kizuna scene name");
        }
        KizunaTransitionTarget::OpenSpotSaveKeyboard => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            software_keyboard_create_bind(
                parent, 64, "".into(), Mess::get("MID_PFC_KB_SPOT_NAME"), "".into(),
                0, std::ptr::null(), None,
            );
            KIZUNA_STATE = KizunaState::Keyboard(KizunaKeyboardContext::for_spot_name(ctx.return_to));
            println!("[PhotoMode+] Keyboard opened for photo spot name");
        }
        KizunaTransitionTarget::OpenCameraKeyboard { field } => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            crate::camera_control::open_camera_keyboard(parent, field);
            KIZUNA_STATE = KizunaState::Keyboard(
                KizunaKeyboardContext::for_camera_field(field, ctx.return_to)
            );
        }
        KizunaTransitionTarget::OpenCharKeyboard { field } => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            crate::char_control::open_char_keyboard(parent, field);
            KIZUNA_STATE = KizunaState::Keyboard(
                KizunaKeyboardContext::for_char_field(field)
            );
        }
        KizunaTransitionTarget::OpenLightKeyboard { field } => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            crate::light_control::open_light_keyboard(parent, field);
            KIZUNA_STATE = KizunaState::Keyboard(
                KizunaKeyboardContext::for_light_field(field, ctx.return_to)
            );
        }
        KizunaTransitionTarget::OpenExitDialog => {
            return_to_state(ctx.return_to);
            KIZUNA_STATE = KizunaState::Dialog(KizunaDialogPurpose::ExitConfirm);
            let parent = &*(KIZUNA.suspend_proc as *const ProcInst);
            YesNoDialog::bind::<KizunaExitDialog>(
                parent,
                Mess::get("MID_PFC_EXIT_CONFIRM").to_string(),
                Mess::get("MID_PFC_EXIT_YES").to_string(),
                Mess::get("MID_PFC_EXIT_CANCEL").to_string(),
            );
            println!("[PhotoMode+] Exit confirmation dialog opened");
        }
        KizunaTransitionTarget::OpenDeleteSceneDialog(idx) => {
            return_to_state(ctx.return_to);
            KIZUNA_STATE = KizunaState::Dialog(KizunaDialogPurpose::DeleteScene(idx));
            let parent = &*(KIZUNA.suspend_proc as *const ProcInst);
            let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
            let name = names.get(idx).cloned().unwrap_or_default();
            drop(names);
            let message = format!("{} '{}'?", Mess::get("MID_PFC_DLG_DELETE"), name);
            let no_text = Mess::get("MID_PFC_DLG_NO").to_string();
            let yes_text = Mess::get("MID_PFC_DLG_YES").to_string();
            YesNoDialog::bind::<KizunaDeleteSceneDialog>(parent, message, no_text, yes_text);
            println!("[PhotoMode+] Delete scene dialog opened for idx={}", idx);
        }
        KizunaTransitionTarget::OpenDeleteSpotDialog(idx) => {
            return_to_state(ctx.return_to);
            KIZUNA_STATE = KizunaState::Dialog(KizunaDialogPurpose::DeleteSpot(idx));
            let parent = &*(KIZUNA.suspend_proc as *const ProcInst);
            let names = KIZUNA_SPOT_NAMES.lock().unwrap();
            let name = names.get(idx).cloned().unwrap_or_default();
            drop(names);
            let message = format!("{} '{}'?", Mess::get("MID_PFC_DLG_DELETE"), name);
            let no_text = Mess::get("MID_PFC_DLG_NO").to_string();
            let yes_text = Mess::get("MID_PFC_DLG_YES").to_string();
            YesNoDialog::bind::<KizunaDeleteSpotDialog>(parent, message, no_text, yes_text);
            println!("[PhotoMode+] Delete spot dialog opened for idx={}", idx);
        }
        KizunaTransitionTarget::OpenRenameSceneKeyboard(idx) => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
            let current_name = names.get(idx).cloned().unwrap_or_default();
            drop(names);
            software_keyboard_create_bind(
                parent, 64, current_name.as_str().into(),
                Mess::get("MID_PFC_KB_RENAME"), Mess::get("MID_PFC_KB_ENTER"),
                0, std::ptr::null(), None,
            );
            KIZUNA_STATE = KizunaState::Keyboard(KizunaKeyboardContext::new(
                KizunaKeyboardPurpose::RenamingScene(idx), ctx.return_to,
            ));
            println!("[PhotoMode+] Rename scene keyboard opened for idx={}", idx);
        }
        KizunaTransitionTarget::OpenRenameSpotKeyboard(idx) => {
            return_to_state(ctx.return_to);
            let parent = KIZUNA.suspend_proc;
            let names = KIZUNA_SPOT_NAMES.lock().unwrap();
            let current_name = names.get(idx).cloned().unwrap_or_default();
            drop(names);
            software_keyboard_create_bind(
                parent, 64, current_name.as_str().into(),
                Mess::get("MID_PFC_KB_RENAME"), Mess::get("MID_PFC_KB_ENTER"),
                0, std::ptr::null(), None,
            );
            KIZUNA_STATE = KizunaState::Keyboard(KizunaKeyboardContext::new(
                KizunaKeyboardPurpose::RenamingSpot(idx), ctx.return_to,
            ));
            println!("[PhotoMode+] Rename spot keyboard opened for idx={}", idx);
        }
        KizunaTransitionTarget::ApplySpot => {
            return_to_state(ctx.return_to);
            let parent = &*(KIZUNA.suspend_proc as *const ProcInst);
            crate::scenes::start_spot_apply_proc(parent);
            KIZUNA_STATE = KizunaState::SpotApply;
        }
        KizunaTransitionTarget::ApplyScene => {
            return_to_state(ctx.return_to);
            if let Some(ref scene) = crate::state::PENDING_RESTORE_SCENE {
                crate::restore::start_kizuna_restore_proc(scene);
                KIZUNA_STATE = KizunaState::SceneRestore;
            }
        }
        KizunaTransitionTarget::Exit => {
            perform_kizuna_exit(hub_seq);
        }
    }
}

/// Handle keyboard result and return to appropriate state.
unsafe fn handle_keyboard_result(ctx: KizunaKeyboardContext) {
    match ctx.purpose {
        KizunaKeyboardPurpose::SceneName => {
            if let Some(result) = software_keyboard_get_result(None) {
                let name = result.to_string();
                if !name.trim().is_empty() {
                    let mut scene = crate::scenes::capture_kizuna_scene();
                    scene.name = name;
                    match crate::scenes::save_kizuna_scene(&scene) {
                        Ok(()) => {
                            println!("[PhotoMode+] Kizuna scene saved: {}", scene.name);
                            crate::state::KIZUNA_SCENE_NAMES.lock().unwrap().clear();
                            crate::state::KIZUNA_LOADED_SCENES.lock().unwrap().clear();
                        }
                        Err(e) => println!("[PhotoMode+] Failed to save kizuna scene: {}", e),
                    }
                } else {
                    println!("[PhotoMode+] Scene save cancelled (empty name)");
                }
            }
            return_to_state(ctx.return_to);
        }
        KizunaKeyboardPurpose::SpotName => {
            if let Some(result) = software_keyboard_get_result(None) {
                let name = result.to_string();
                if !name.trim().is_empty() {
                    let mut spot = crate::scenes::capture_current_photo_spot();
                    spot.name = name;
                    match crate::scenes::save_photo_spot(&spot) {
                        Ok(()) => {
                            println!("[PhotoMode+] Photo spot saved: {}", spot.name);
                            // Invalidate cached spots so next Load Spot re-parses from disk
                            KIZUNA_SPOT_NAMES.lock().unwrap().clear();
                            KIZUNA_LOADED_SPOTS.lock().unwrap().clear();
                        }
                        Err(e) => println!("[PhotoMode+] Failed to save photo spot: {}", e),
                    }
                } else {
                    println!("[PhotoMode+] Spot save cancelled (empty name)");
                }
            }
            // Return to FreeCam after spot save
            return_to_state(ctx.return_to);
        }
        KizunaKeyboardPurpose::CameraField(ref field) => {
            if let Some(result) = software_keyboard_get_result(None) {
                let result_str = result.to_string();
                crate::camera_control::apply_camera_keyboard_result(field, &result_str);
            }
            // Reset state so is_kizuna_menu_active() is false before reopening
            return_to_state(ctx.return_to);
            crate::camera_control::open_camera_menu_with_return(ctx.return_to);
        }
        KizunaKeyboardPurpose::CharField(ref field) => {
            if let Some(result) = software_keyboard_get_result(None) {
                let result_str = result.to_string();
                crate::char_control::apply_char_keyboard_result(field, &result_str);
            }
            return_to_state(KizunaReturnTarget::CharacterControl);
            crate::char_control::open_char_control_menu();
        }
        KizunaKeyboardPurpose::LightField(ref field) => {
            if let Some(result) = software_keyboard_get_result(None) {
                let result_str = result.to_string();
                crate::light_control::apply_light_keyboard_result(field, &result_str);
            }
            return_to_state(ctx.return_to);
            crate::light_control::open_light_menu();
        }
        KizunaKeyboardPurpose::RenamingScene(idx) => {
            if let Some(result) = software_keyboard_get_result(None) {
                let name = result.to_string();
                if !name.trim().is_empty() {
                    crate::scenes::rename_kizuna_scene_by_index(idx, &name);
                    println!("[PhotoMode+] Renamed kizuna scene idx={} to '{}'", idx, name);
                }
            }
            reopen_kizuna_scene_list();
        }
        KizunaKeyboardPurpose::RenamingSpot(idx) => {
            if let Some(result) = software_keyboard_get_result(None) {
                let name = result.to_string();
                if !name.trim().is_empty() {
                    crate::scenes::rename_spot_by_index(idx, &name);
                    println!("[PhotoMode+] Renamed photo spot idx={} to '{}'", idx, name);
                }
            }
            reopen_kizuna_spot_list();
        }
    }
}

/// Return to the appropriate base state based on return target.
unsafe fn return_to_state(target: KizunaReturnTarget) {
    match target {
        KizunaReturnTarget::FreeCam => {
            KIZUNA_STATE = KizunaState::FreeCam;
        }
        KizunaReturnTarget::CharacterControl => {
            KIZUNA_STATE = KizunaState::CharacterControl;
        }
    }
    transition_kizuna_ui();
}

/// Open vanilla photo menus bound to the suspend proc.
/// If a slot was already selected, opens EditDispos directly; otherwise opens slot selector.
pub(crate) unsafe fn open_vanilla_menus() {
    use crate::kizuna_photo;
    let parent = KIZUNA.suspend_proc;
    if kizuna_photo::KIZUNA_SLOT_SELECTED {
        kizuna_photo::open_edit_dispos_menu(parent);
    } else {
        kizuna_photo::open_slot_selector(parent);
    }
    KIZUNA_STATE = KizunaState::VanillaMenus;
    set_vanilla_photo_keyhelp();
    println!("[PhotoMode+] + pressed: opened vanilla menus (slot_selected={})", kizuna_photo::KIZUNA_SLOT_SELECTED);
}

/// Perform full kizuna exit (cleanup, restore hub UI, transition to walking).
unsafe fn perform_kizuna_exit(hub_seq: &engage::hub::hubsequence::HubSequence) {
    // Save timezone state before cleanup (cleanup resets SESSION to default)
    let saved_tz = SESSION.original_timezone.take();
    let current_tz = SESSION.timezone;
    crate::kizuna_photo::cleanup_kizuna_photo();
    // Restore original timezone if it was changed during kizuna session
    if let Some(original_tz) = saved_tz {
        if original_tz != current_tz {
            crate::time_of_day::change_time_of_day(original_tz);
        }
    }
    // Restore light rotation if modified
    crate::light_control::restore_light_values();
    // Release suspend proc — unbinds from HubSequence, Tick resumes
    release_suspend_proc();
    crate::state::PHOTO_PATH = crate::photo_core::PhotoPath::Somniel;
    SESSION.photograph_mode_sequence = None;
    // Walking transition waits for MINUS release via direct pad check (not ButtonMask)
    KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
        target: KizunaTransitionTarget::Walking,
        waiting_for: ButtonMask::empty(), // Walking checks pad.npad_state.buttons.minus() directly
        return_to: KizunaReturnTarget::FreeCam,
    });
    SESSION.cam_initialized = false;
    set_hub_camera_enabled(hub_seq, true);
    // Clear our custom keyhelp before restoring hub UI
    key_help_clear(None);
    set_hub_ui_visible(hub_seq, true);
    let pc = get_hub_player_controller(hub_seq);
    if !pc.is_null() {
        hub_player_controller_show(pc, None);
    }
    println!("[PhotoMode+] Kizuna free cam OFF (exit confirmed)");
}

/// Re-hide hub UI after an async child proc (keyboard/dialog/SpotApply) dies.
/// Hub camera and player can get re-shown by the proc system; force them hidden.
/// Respects KIZUNA.map_player_visible / KIZUNA.map_npcs_visible toggle states.
unsafe fn re_hide_hub_ui(hub_seq: &engage::hub::hubsequence::HubSequence) {
    set_hub_camera_enabled(hub_seq, false);
    set_hub_ui_visible(hub_seq, false);
    // Player: respect toggle
    let pc = get_hub_player_controller(hub_seq);
    if !pc.is_null() {
        if crate::state::KIZUNA.map_player_visible {
            hub_player_controller_show(pc, None);
        } else {
            hub_player_controller_hide(pc, None);
        }
    }
    // NPCs: respect toggle
    if crate::state::KIZUNA.map_npcs_visible {
        let hub_ptr = KIZUNA.hub_sequence;
        let locator_group = *(hub_ptr.add(0xC8) as *const *const u8);
        if !locator_group.is_null() {
            let active_group_root = *(locator_group.add(0x10) as *const *const u8);
            if !active_group_root.is_null() {
                gameobject_set_active(active_group_root, true, None);
            }
        }
    }
}

/// Kizuna child-proc lifecycle handler.
/// Called from shared tick_menu_active when ProcInst.m_Child becomes null.
/// Reads hub_seq from KIZUNA.hub_sequence global (always set before tick runs).
pub(crate) unsafe fn handle_kizuna_child_died() {
    let hub_seq = &*(KIZUNA.hub_sequence as *const engage::hub::hubsequence::HubSequence);
    let old_state = KIZUNA_STATE.clone();
    println!("[PhotoMode+] Child proc died, state was: {:?}", old_state);

    match old_state {
        KizunaState::Keyboard(ctx) => {
            for slot in all_kizuna_menus() { *slot = None; }
            handle_keyboard_result(ctx);
        }
        KizunaState::Dialog(purpose) => {
            for slot in all_kizuna_menus() { *slot = None; }
            // Dialog closed without vtable callback (B-dismiss).
            // If a callback already set Transition, state won't be Dialog and _ catches it.
            match purpose {
                KizunaDialogPurpose::ExitConfirm => {
                    re_hide_hub_ui(hub_seq);
                    return_to_state(KizunaReturnTarget::FreeCam);
                }
                KizunaDialogPurpose::DeleteScene(_) => {
                    // B-dismiss — cache unchanged, just reopen
                    KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                        target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SceneList),
                        waiting_for: ButtonMask::B,
                        return_to: KizunaReturnTarget::FreeCam,
                    });
                }
                KizunaDialogPurpose::DeleteSpot(_) => {
                    // B-dismiss — cache unchanged, just reopen
                    KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                        target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::SpotList),
                        waiting_for: ButtonMask::B,
                        return_to: KizunaReturnTarget::FreeCam,
                    });
                }
            }
        }
        KizunaState::SpotApply | KizunaState::SceneRestore => {
            for slot in all_kizuna_menus() { *slot = None; }
            re_hide_hub_ui(hub_seq);
            return_to_state(KizunaReturnTarget::FreeCam);
        }
        KizunaState::Menu(ref ctx) => {
            // A menu proc died while state is Menu. This can happen during L/R
            // expression cycling (old menu close_anime_all finishes after new one opens).
            // If a replacement menu is still alive, don't clear refs — just ignore.
            let any_alive = all_kizuna_menus().iter().any(|slot| slot.is_some());
            if any_alive {
                println!("[PhotoMode+] Menu child died but replacement menu alive, ignoring");
            } else {
                // No menus alive — unexpected death. Return to the menu's return target
                // to prevent getting stuck.
                println!("[PhotoMode+] Menu child died with no menus alive, recovering to {:?}", ctx.return_to);
                return_to_state(ctx.return_to.clone());
            }
        }
        _ => {
            // Stale child-died — already transitioned via tick, just ignore
        }
    }
}

/// Set vanilla photo mode key help for edit dispos / slot selector.
/// In somniel, PhotographModeSequence sets this; in kizuna we must do it ourselves.
unsafe fn set_vanilla_photo_keyhelp() {
    let khid: &'static Il2CppString = "KHID_写真撮影_配置編集".into();
    key_help_clear(None);
    key_help_add(khid, None);
    key_help_set_visible(true, None);
}

/// Handle vanilla menu child-died events in VanillaMenus state.
/// Dispatches pending actions from ReturnHandler delegates, or returns to FreeCam.
unsafe fn handle_vanilla_menu_child_died(hub_seq: &engage::hub::hubsequence::HubSequence) {
    use crate::kizuna_photo;

    let parent = KIZUNA.suspend_proc;

    use kizuna_photo::VanillaMenuPending;
    let pending = kizuna_photo::VANILLA_MENU_PENDING;
    kizuna_photo::VANILLA_MENU_PENDING = VanillaMenuPending::None;

    match pending {
        VanillaMenuPending::EditDispos => {
            kizuna_photo::KIZUNA_SLOT_SELECTED = true;
            println!("[PhotoMode+] VanillaMenus child died: opening edit dispos");
            kizuna_photo::open_edit_dispos_menu(parent);
            set_vanilla_photo_keyhelp();
        }
        VanillaMenuPending::SlotSelector => {
            println!("[PhotoMode+] VanillaMenus child died: opening slot selector");
            kizuna_photo::open_slot_selector(parent);
            set_vanilla_photo_keyhelp();
        }
        VanillaMenuPending::Submenu(label) => {
            println!("[PhotoMode+] VanillaMenus child died: opening submenu {}", label);
            kizuna_photo::open_submenu(parent, label);
            set_vanilla_photo_keyhelp();
        }
        VanillaMenuPending::SubmenuClosed => {
            println!("[PhotoMode+] VanillaMenus child died: submenu closed, reopening edit dispos");
            kizuna_photo::open_edit_dispos_menu(parent);
            set_vanilla_photo_keyhelp();
        }
        VanillaMenuPending::None => {
            // No pending action — return to FreeCam
            // Hide aura effects if still visible
            if !crate::state::KIZUNA.dispos_manager.is_null() {
                crate::bindings::dispos_manager_dispos_effect_fade_out(
                    crate::state::KIZUNA.dispos_manager, None);
            }
            println!("[PhotoMode+] VanillaMenus child died: returning to FreeCam");
            re_hide_hub_ui(hub_seq);
            return_to_state(KizunaReturnTarget::FreeCam);
        }
    }
}

// ============================================
// Kizuna Free Camera — HubSequence.Persistent Hook
// ============================================

/// Hook HubSequence.Persistent to add free camera toggle in any hub walking state.
/// MINUS toggles free cam. When free cam is active, the suspend proc (bound to
/// HubSequence) blocks Tick, so no pad suppression is needed — we read pad directly.
#[skyline::hook(offset = 0x23f2db0)]
pub fn hub_sequence_persistent_hook(this: &engage::hub::hubsequence::HubSequence, method_info: OptionalMethod) {
    let pad = get_instance::<Pad>();
    crate::input::set_current_pad(pad);

    unsafe {

        match &KIZUNA_STATE {
            KizunaState::Walking => {
                // Hub suppression disabled — allow photo mode entry everywhere
                // let in_hub = crate::bindings::GameUserData::get_instance()
                //     .map_or(true, |gud| gud.get_sequence() == 4);
                let pressed_minus = pad.npad_state.buttons.minus()
                    && !pad.old_buttons.minus();
                // Don't start kizuna if already in vanilla somniel photo mode
                if pressed_minus && matches!(PHOTO_STATE, PhotoState::Inactive) && !crate::bindings::is_hub_sequence_bound(this as *const _ as *const u8) {
                    KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                        target: KizunaTransitionTarget::FreeCam,
                        waiting_for: ButtonMask::empty(), // Walking→FreeCam checks pad.minus() directly
                        return_to: KizunaReturnTarget::FreeCam,
                    });
                    SESSION.cam_initialized = false;
                    KIZUNA.hub_sequence = this as *const _ as *const u8;
                    set_hub_camera_enabled(this, false);
                    set_hub_ui_visible(this, false);
                    // Capture player position before hiding (transform is valid while active)
                    // HubPlayerController is a plain C# class (NOT a Component), so we
                    // read m_PlayerRoot (GameObject at offset 0x28) and get its transform.
                    let pc = get_hub_player_controller(this);
                    if !pc.is_null() {
                        let player_root = *(pc.add(0x28) as *const *const u8); // m_PlayerRoot (GameObject)
                        if !player_root.is_null() {
                            let pc_transform = crate::bindings::gameobject_get_transform(player_root, None);
                            if !pc_transform.is_null() {
                                KIZUNA.player_pos = crate::bindings::transform_get_position(pc_transform, None);
                                println!("[PhotoMode+] Player position: ({:.1}, {:.1}, {:.1})",
                                    KIZUNA.player_pos.x, KIZUNA.player_pos.y, KIZUNA.player_pos.z);
                            } else {
                                println!("[PhotoMode+] WARNING: Failed to capture player position (transform null)");
                            }
                        } else {
                            println!("[PhotoMode+] WARNING: m_PlayerRoot is null");
                        }
                        hub_player_controller_hide(pc, None);
                    } else {
                        println!("[PhotoMode+] WARNING: Failed to capture player position (HubPlayerController null)");
                    }
                    init_free_cam();
                    // Save original timezone for restore on exit
                    let current_tz = crate::bindings::hub_variable_get_timezone_type(None);
                    SESSION.original_timezone = Some(current_tz);
                    SESSION.timezone = current_tz;
                    // Bind suspend proc to HubSequence — suspends Tick, blocks hub input
                    create_suspend_proc();
                    // Initialize kizuna photo mode (DisposManager + locators)
                    crate::kizuna_photo::init_kizuna_photo();
                    println!("[PhotoMode+] Kizuna free cam ON");
                } else {
                    // Normal hub walking
                    call_original!(this, method_info);
                }
            }

            KizunaState::Transition(ref ctx) => {
                // Unified tick-driven transition: wait for buttons to be released.
                // Pad is read directly — suspend proc blocks Tick, no suppression needed.
                use crate::buttons::Button;
                let btn_a = Button::A.held(pad);
                let btn_b = Button::B.held(pad);
                let btn_x = Button::X.held(pad);
                let btn_y = Button::Y.held(pad);
                let btn_r3 = Button::R3.held(pad);
                let btn_l3 = Button::L3.held(pad);

                let buttons_released = match ctx.target {
                    KizunaTransitionTarget::Walking => !pad.npad_state.buttons.minus(),
                    KizunaTransitionTarget::FreeCam if ctx.waiting_for.is_empty() => {
                        !pad.npad_state.buttons.minus()
                    }
                    _ => ctx.waiting_for.all_released(btn_a, btn_b, btn_x, btn_y, btn_r3, btn_l3),
                };

                if buttons_released {
                    // Take ownership of the context
                    let old = std::mem::replace(&mut KIZUNA_STATE, KizunaState::FreeCam);
                    if let KizunaState::Transition(ctx) = old {
                        match &ctx.target {
                            KizunaTransitionTarget::Walking => {
                                crate::state::PHOTO_PATH = crate::photo_core::PhotoPath::Somniel;
                                KIZUNA_STATE = KizunaState::Walking;
                                call_original!(this, method_info);
                            }
                            KizunaTransitionTarget::FreeCam if ctx.waiting_for.is_empty() => {
                                // Initial entry from Walking → FreeCam
                                crate::state::PHOTO_PATH = crate::photo_core::PhotoPath::Kizuna;
                                KIZUNA_STATE = KizunaState::FreeCam;
                                KIZUNA_SINGLETON_CREATED = false;
                                KIZUNA.help_visible = true;
                                crate::show_keyhelp(crate::types::MenuMode::None);
                                update_free_cam(pad);
                            }
                            _ => {
                                complete_kizuna_transition(ctx, this);
                                // If exit happened, transition to Walking was set — call original for hub
                                if matches!(KIZUNA_STATE, KizunaState::Transition(KizunaTransitionContext { target: KizunaTransitionTarget::Walking, .. })) {
                                    call_original!(this, method_info);
                                    return;
                                }
                            }
                        }
                    }
                } else {
                    // Still transitioning — keep things stable but don't process input
                    match ctx.target {
                        KizunaTransitionTarget::Walking => call_original!(this, method_info),
                        _ => {
                            apply_free_cam();
                            crate::look_at::tick_kizuna_look_at();
                        }
                    }
                }
            }

            KizunaState::FreeCam => {
                KIZUNA.hub_sequence = this as *const _ as *const u8;
                crate::photo_core::tick_free_cam(pad);
            }

            KizunaState::CharacterControl => {
                KIZUNA.hub_sequence = this as *const _ as *const u8;
                crate::photo_core::tick_char_control(pad);
            }

            // Menu/Keyboard/Dialog/SpotApply/SceneRestore — unified tick via photo_core
            KizunaState::Menu(_) | KizunaState::Keyboard(_) |
            KizunaState::Dialog(_) | KizunaState::SpotApply | KizunaState::SceneRestore => {
                KIZUNA.hub_sequence = this as *const _ as *const u8;
                crate::photo_core::tick_menu_active(pad);
            }

            KizunaState::VanillaMenus => {
                KIZUNA.hub_sequence = this as *const _ as *const u8;
                // Vanilla menus bind to suspend proc — check its m_Child
                let child = *(KIZUNA.suspend_proc.add(0x38) as *const *const u8);
                if child.is_null() {
                    // Child died — check pending actions from return handlers
                    handle_vanilla_menu_child_died(this);
                }
                apply_free_cam();
                crate::look_at::tick_kizuna_look_at();
            }
        }

    }
}

// HubSequence.Tick hook removed — suspend proc naturally blocks Tick via m_Suspend.

// ============================================
// Kizuna Free Camera — HubMiniMap.Update Hook
// ============================================

/// Hook HubMiniMap.Update to prevent it from re-showing the minimap during free cam.
/// HubMiniMap.Update is a MonoBehaviour that calls IsShow() → SetActive(true) every frame,
/// which overrides our hide. Skipping Update entirely while blocking keeps the minimap hidden.
#[skyline::hook(offset = 0x28bd0a0)]
pub fn hub_minimap_update_hook(this: *const u8, method_info: OptionalMethod) {
    if is_kizuna_blocking_input() {
        unsafe {
            if !MINIMAP_HOOK_LOGGED {
                MINIMAP_HOOK_LOGGED = true;
                println!("[PhotoMode+] HubMiniMap.Update hook blocking! this={:p}", this);
            }
        }
        return;
    }
    unsafe { MINIMAP_HOOK_LOGGED = false; }
    call_original!(this, method_info);
}

// ============================================
// Vanilla menu BCall/ACall hooks — prevent vanilla code from accessing
// non-existent PhotographSequence parent during kizuna mode.
// ============================================

/// Hook PhotographEditDisposMenu.PlusCall.
/// In kizuna mode, dismiss the menu and return to FreeCam.
/// KIZUNA_SLOT_SELECTED remains true so next + reopens edit dispos directly.
#[skyline::hook(offset = 0x2692c60)]
pub fn edit_dispos_plus_call_hook(this: *const u8, method_info: OptionalMethod) -> i32 {
    unsafe {
        if KIZUNA.photo_ready {
            // Clear all pending flags so child-died returns to FreeCam
            crate::kizuna_photo::VANILLA_MENU_PENDING = crate::kizuna_photo::VanillaMenuPending::None;
            println!("[PhotoMode+] EditDispos PlusCall: dismissing placement menus");
            return 0x201; // close menu → child-died → FreeCam
        }
    }
    call_original!(this, method_info)
}

/// Hook PhotographSelectDisposMenu.PlusCall.
/// In kizuna mode, dismiss the menu and return to FreeCam.
/// KIZUNA_SLOT_SELECTED preserved so next + remembers context.
#[skyline::hook(offset = 0x2697d50)]
pub fn select_dispos_plus_call_hook(this: *const u8, method_info: OptionalMethod) -> i32 {
    unsafe {
        if KIZUNA.photo_ready {
            // Clear all pending flags so child-died returns to FreeCam
            crate::kizuna_photo::VANILLA_MENU_PENDING = crate::kizuna_photo::VanillaMenuPending::None;
            println!("[PhotoMode+] SelectDispos PlusCall: dismissing placement menus");
            return 0x201; // close menu → child-died → FreeCam
        }
    }
    call_original!(this, method_info)
}

/// Hook PhotographEditDisposMenu.BCall.
/// In kizuna mode, invoke the return handler with label=1 (vanilla cancel behavior)
/// and close the menu. The return handler sets VANILLA_MENU_PENDING::SlotSelector so
/// child-died will reopen the slot selector.
#[skyline::hook(offset = 0x2692ea0)]
pub fn edit_dispos_bcall_hook(this: *const u8, method_info: OptionalMethod) -> i32 {
    unsafe {
        if KIZUNA.photo_ready {
            // Vanilla BCall always invokes return handler with label=1 (cancel/back)
            let return_handler = *(this.add(0xF0) as *const *const u8);
            if !return_handler.is_null() {
                crate::bindings::edit_dispos_return_handler_invoke(return_handler, 1, None);
            }
            println!("[PhotoMode+] EditDispos BCall: back to slot selector");
            return 0x201; // close menu
        }
    }
    call_original!(this, method_info)
}

/// Hook PhotographSelectDisposMenu.BCall.
/// In kizuna mode, fade out effects and close — child-died returns to FreeCam.
#[skyline::hook(offset = 0x2697db0)]
pub fn select_dispos_bcall_hook(this: *const u8, method_info: OptionalMethod) -> i32 {
    unsafe {
        if KIZUNA.photo_ready {
            // Hide aura effects (vanilla return handler does this)
            if !crate::state::KIZUNA.dispos_manager.is_null() {
                crate::bindings::dispos_manager_dispos_effect_fade_out(
                    crate::state::KIZUNA.dispos_manager, None);
            }
            // Reset so next + press goes to slot selection again
            crate::kizuna_photo::KIZUNA_SLOT_SELECTED = false;
            println!("[PhotoMode+] SelectDispos BCall: closing (return to free cam)");
            return 0x201; // close menu
        }
    }
    call_original!(this, method_info)
}

/// Hook PhotographSelectDisposMenu.ACall to track slot selection in kizuna mode.
/// In kizuna mode, don't call original — vanilla ACall navigates via PhotographSequence
/// parent which doesn't exist. Handle entirely ourselves.
#[skyline::hook(offset = 0x2697d80)]
pub fn select_dispos_acall_hook(this: *const u8, method_info: OptionalMethod) -> i32 {
    unsafe {
        if KIZUNA.photo_ready {
            // Hide aura effects (vanilla return handler does this for all labels)
            if !crate::state::KIZUNA.dispos_manager.is_null() {
                crate::bindings::dispos_manager_dispos_effect_fade_out(
                    crate::state::KIZUNA.dispos_manager, None);
            }
            crate::kizuna_photo::KIZUNA_SLOT_SELECTED = true;
            crate::kizuna_photo::VANILLA_MENU_PENDING = crate::kizuna_photo::VanillaMenuPending::EditDispos;
            println!("[PhotoMode+] SelectDispos ACall: slot selected, pending edit dispos");
            return 0x201; // close menu — child-died will open edit dispos
        }
    }
    call_original!(this, method_info)
}

// ============================================
// GetAccDataSet Hook (real accessory data for kizuna photo mode)
// ============================================

/// Hook PhotographTopSequence.GetAccDataSet to create real UnitAccDataSets on the fly.
/// In vanilla Somniel, StartSequence pre-populates m_UnitAccDataSetList for all player units.
/// In kizuna mode, the list starts empty. When SetUpCharacter calls GetAccDataSet(unit) and
/// the unit isn't in the list, we create a real UnitAccDataSet from the unit's actual accessories
/// and add it to the list so subsequent lookups find it.
///
/// Falls back to dummy only if `this` is null (shouldn't happen after singleton init).
#[skyline::hook(offset = 0x2809770)]
pub fn get_acc_data_set_hook(this: *const u8, unit: *const u8, method_info: OptionalMethod) -> *const u8 {
    unsafe {
        if this.is_null() {
            println!("[PhotoMode+] GetAccDataSet: this is null, returning dummy");
            return crate::kizuna_photo::create_dummy_acc_data_set();
        }
        let result = call_original!(this, unit, method_info);
        if !result.is_null() {
            return result;
        }

        println!("[PhotoMode+] GetAccDataSet: original returned null, creating on-demand");
        // Unit not in list — create a real UnitAccDataSet from their actual accessories
        if !unit.is_null() {
            if let Some(acc_set) = create_real_acc_data_set(this, unit) {
                println!("[PhotoMode+] GetAccDataSet: created real acc set at {:p}", acc_set);
                return acc_set;
            }
            println!("[PhotoMode+] GetAccDataSet: create_real_acc_data_set failed, using dummy");
        } else {
            println!("[PhotoMode+] GetAccDataSet: unit is null, using dummy");
        }

        // Final fallback (shouldn't normally reach here)
        crate::kizuna_photo::create_dummy_acc_data_set()
    }
}

/// Create a real UnitAccDataSet from a Unit's equipped accessories and add it to the list.
unsafe fn create_real_acc_data_set(top_seq: *const u8, unit: *const u8) -> Option<*const u8> {
    use unity::il2cpp::class::Il2CppClass;

    // Find the UnitAccDataSet class
    let class = Il2CppClass::from_name("App", "PhotographTopSequence/UnitAccDataSet").ok()?;

    // Allocate and construct with real unit data
    let obj: &'static mut u8 = unity::il2cpp::instantiate_class(class).ok()?;
    let obj_ptr = obj as *mut u8 as *const u8;
    crate::bindings::unit_acc_data_set_ctor(obj_ptr, unit, None);

    // Add to m_UnitAccDataSetList (offset 0x80 on PhotographTopSequence)
    let list_ptr = *(top_seq.add(0x80) as *const *mut u8);
    if !list_ptr.is_null() {
        let list_obj = &mut *(list_ptr as *mut unity::system::List<unity::prelude::Il2CppString>);
        if let Some(add_method) = list_obj.get_class().get_methods().iter()
            .find(|m| m.get_name() == Some(String::from("Add")))
        {
            let add_fn: extern "C" fn(*mut u8, *const u8, &unity::il2cpp::method::MethodInfo) =
                std::mem::transmute(add_method.method_ptr);
            add_fn(list_ptr, obj_ptr, add_method);
        }
    }

    Some(obj_ptr)
}
