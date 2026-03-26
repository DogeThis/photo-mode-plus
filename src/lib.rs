#![feature(ptr_sub_ptr)]
#![allow(static_mut_refs)]

// Core modules
pub mod types;
pub mod bindings;
pub mod photography;
pub mod state_machine;  // Unified photo state machine (superset)
pub mod kizuna_state;   // Kizuna state machine types (legacy, being merged)
pub mod photo_core;     // Unified photo mode core (PhotoPath, dispatchers)
pub mod state;
pub mod camera;
pub mod time_of_day;
pub mod restore;
pub mod scenes;
pub mod math;
pub mod input;
pub mod field_photo;
pub mod kizuna_photo;
pub mod kizuna_mode;
pub mod kizuna_menus;
pub mod locators;
pub mod char_control;
pub mod camera_control;
pub mod light_control;
pub mod look_at;
pub mod dialogs;
pub mod titlebar;
pub mod buttons;

/// Max characters for scene name input (naming + renaming)
const SCENE_NAME_MAX_LEN: i32 = 64;

/// Current zone display name (localized) for UI display — module-local.
static mut CURRENT_ZONE_DISPLAY: Option<String> = None;

/// Reset zone display (called from kizuna cleanup).
pub(crate) unsafe fn reset_zone_display() {
    CURRENT_ZONE_DISPLAY = None;
}

// Re-export commonly used items from modules
use crate::state::{
    SESSION, PHOTO_STATE,
    LAST_LOADED_SCENE_INDEX, GLOBAL_FRAME, SCENE_PRESETS,
    KIZUNA,
};
use crate::state_machine::{PhotoState, MenuContext, KeyboardContext, KeyboardPurpose, DialogPurpose, TransitionContext, TransitionTarget, ButtonMask, parent_menu_for};
use crate::types::MenuMode;
use crate::photography::*;
use crate::bindings::{
    basic_menu_content_create, basic_menu_set_select_index,
    titlebar_get_instance, titlebar_open_header, titlebar_close_header,
    software_keyboard_create_bind, software_keyboard_get_result,
    object_get_name,
    hub_variable_get_timezone_type,
    key_help_clear, key_help_add, key_help_set_visible,
    photograph_set_camera_key_help_visible,
    Framework, monobehaviour_start_coroutine,
    photograph_mode_sequence_photograph_coroutine, game_sound_post_event,
    proc_inst_next, proc_inst_bind,
};
use crate::camera::{apply_free_cam, init_free_cam};
use crate::time_of_day::change_time_of_day;
use crate::scenes::{get_zone_scenes, save_scene_to_zone, preview_scene_by_index, load_scene_by_index, load_scene_presets, rename_scene_by_index};

use engage::{pad::Pad, util::get_instance, mess::Mess};
use unity::prelude::*;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuItemAttribute, BasicMenuResult, BasicMenuMethods};
use engage::proc::{Bindable, ProcInst};
use unity::system::List;

// ============================================
// Sensitivity Stepping Table
// ============================================

/// Non-linear sensitivity values: 0.1 increments up to 2.0, then jumps.
/// Named sensitivity presets: (value, MSBT message ID).
pub const SENSITIVITY_PRESETS: [(f32, &str); 5] = [
    (0.1, "MID_PFC_SENS_VLOW"),
    (0.3, "MID_PFC_SENS_LOW"),
    (1.0, "MID_PFC_SENS_NORMAL"),
    (5.0, "MID_PFC_SENS_HIGH"),
    (25.0, "MID_PFC_SENS_VHIGH"),
];

/// Sensitivity values extracted from SENSITIVITY_PRESETS for step_value_table_proportional.
pub fn sensitivity_values() -> [f32; 5] {
    let mut vals = [0.0; 5];
    let mut i = 0;
    while i < 5 {
        vals[i] = SENSITIVITY_PRESETS[i].0;
        i += 1;
    }
    vals
}

/// Find the preset index closest to a given sensitivity value.
pub fn sensitivity_preset_index(value: f32) -> usize {
    SENSITIVITY_PRESETS.iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.0 - value).abs().partial_cmp(&(b.0 - value).abs()).unwrap())
        .map(|(i, _)| i)
        .unwrap_or(2) // default to Normal
}

/// Format sensitivity as its localized preset name.
pub fn format_sensitivity(value: f32) -> String {
    let idx = sensitivity_preset_index(value);
    engage::mess::Mess::get(SENSITIVITY_PRESETS[idx].1).to_string()
}

// ============================================
// Key Help Functions
// ============================================

/// Get the m_AllMenuContent pointer from PhotographSequence
/// PhotographSequence layout: m_AllMenuContent at offset 0x78
pub(crate) fn get_all_menu_content() -> *const u8 {
    unsafe {
        if let Some(seq) = SESSION.photograph_sequence {
            let seq_ptr = seq as *const _ as *const u8;
            *(seq_ptr.add(0x78) as *const *const u8)
        } else if !KIZUNA.all_menu_content.is_null() {
            KIZUNA.all_menu_content
        } else {
            std::ptr::null()
        }
    }
}

/// Show key help bar based on current menu mode
/// Hides the photo mode's hardcoded camera key help and shows our custom KHID
pub(crate) fn show_keyhelp(mode: MenuMode) {
    unsafe {
        // CRITICAL: Hide the photo mode's hardcoded camera key help first
        // This is the m_CameraKeyHelp GameObject that overrides our key help
        let all_menu_content = get_all_menu_content();
        if !all_menu_content.is_null() {
            photograph_set_camera_key_help_visible(all_menu_content, false, None);
        }

        // Now set our custom key help
        let khid: &'static Il2CppString = match mode {
            MenuMode::None => if SESSION.fast_mode {
                "KHID_PFC_FreeCam_Fast".into()
            } else {
                "KHID_PFC_FreeCam".into()
            },
            MenuMode::PhotoCommand | MenuMode::LoadPreset | MenuMode::SavePreset | MenuMode::TimeOfDay => "KHID_PFC_PhotoCmd".into(),
            MenuMode::CameraControl => "KHID_PFC_CamCtrl".into(),
            MenuMode::CharacterControl => "KHID_PFC_CamCtrl".into(),  // Reuse camera control key help
            MenuMode::LightControl => "KHID_PFC_CamCtrl".into(),  // Reuse camera control key help
            // Kizuna/character submenus — reuse camera control key help
            _ => "KHID_PFC_CamCtrl".into(),
        };

        key_help_clear(None);
        key_help_add(khid, None);
        key_help_set_visible(true, None);
    }
}

// ============================================
// Direct Photo Capture (Option B)
// ============================================

/// Trigger photo capture directly by calling the game's PhotographCoroutine
/// on the Framework singleton (the game's main MonoBehaviour).
///
/// This replicates what the game's Tick does when R/L is pressed:
/// 1. Get Framework singleton (MonoBehaviour for StartCoroutine)
/// 2. Create PhotographCoroutine (IEnumerator)
/// 3. Start coroutine on Framework
/// 4. Set m_IsHelpVisible = false
/// 5. Play shutter sound
/// 6. ProcInst.Next + Bind (advance state machine)
fn trigger_photo_capture_direct() {
    unsafe {
        let seq = match SESSION.photograph_mode_sequence {
            Some(s) => s,
            None => return,
        };

        // Get Framework singleton (the game's main MonoBehaviour, always active)
        let framework = match Framework::get_instance() {
            Some(f) => f as *const _ as *const u8,
            None => return,
        };

        // Create and start the photo capture coroutine on Framework
        let coroutine = photograph_mode_sequence_photograph_coroutine(seq, None);
        if coroutine.is_null() { return; }
        monobehaviour_start_coroutine(framework, coroutine, None);

        // Hide all UI before the screenshot captures
        let help_ptr = seq.add(0x88) as *mut bool;  // m_IsHelpVisible
        *help_ptr = false;
        key_help_set_visible(false, None);
        let all_menu_content = get_all_menu_content();
        if !all_menu_content.is_null() {
            photograph_set_camera_key_help_visible(all_menu_content, false, None);
        }

        // Play shutter sound and advance proc state machine
        game_sound_post_event("SE_DLC_System_Picture_take".into(), std::ptr::null(), None);
        proc_inst_next(seq, None);
        proc_inst_bind(seq, None);
    }
}

// ============================================
// Menu Helper Functions
// ============================================

/// Close all open menus and the titlebar
pub(crate) fn close_menus_and_titlebar() {
    unsafe {
        if let Some(menu) = SESSION.preset_menu.take() {
            menu.close_anime_all();
        }
        if let Some(menu) = SESSION.camera_menu.take() {
            menu.close_anime_all();
        }
        if let Some(menu) = SESSION.character_menu.take() {
            menu.close_anime_all();
        }
        if let Some(menu) = SESSION.light_menu.take() {
            menu.close_anime_all();
        }
        let titlebar = titlebar_get_instance(None);
        if !titlebar.is_null() {
            titlebar_close_header(titlebar, None);
        }
        hide_titlebar_face_icon();
    }
}

pub(crate) fn close_preset_menu() {
    close_menus_and_titlebar();
    unsafe {
        PHOTO_STATE = PhotoState::FreeCam;
        show_keyhelp(MenuMode::None);
    }
}

pub(crate) use crate::titlebar::{open_titlebar, open_titlebar_with_slot, update_character_control_titlebar, hide_titlebar_face_icon, SLOT_TITLEBAR};

/// Shared menu builder: content, item list, bind to parent, with configurable name.
/// Both somniel and kizuna modes call this with their respective parent ProcInst.
pub(crate) unsafe fn build_menu_with_parent<T: BasicMenuItemMethods>(
    count: usize,
    patch_fn: fn(&mut BasicMenuItem),
    parent: &ProcInst,
    menu_name: &str,
) -> Option<&'static BasicMenu<BasicMenuItem>> {
    let menu_content = basic_menu_content_create(None)?;
    let list = List::<BasicMenuItem>::with_capacity(count as i32).ok()?;
    for _ in 0..count {
        let item = BasicMenuItem::new_impl::<T>();
        patch_fn(item);
        list.add(item);
    }
    let menu = BasicMenu::new(list, menu_content);
    menu.set_show_row_num(count.min(8) as i32);
    let descs = menu.create_default_desc();
    menu.create_bind(parent, descs, menu_name);
    menu.bind_parent_menu();
    Some(menu)
}

/// Build a menu with standard boilerplate for somniel photo mode.
fn build_menu<T: BasicMenuItemMethods>(
    count: usize,
    patch_fn: fn(&mut BasicMenuItem),
) -> Option<&'static BasicMenu<BasicMenuItem>> {
    unsafe {
        let seq = SESSION.photograph_sequence?;
        let parent = &*(seq as *const _ as *const ProcInst);
        build_menu_with_parent::<T>(count, patch_fn, parent, "PhotoModePlusMenu")
    }
}

use crate::dialogs::{show_save_confirmation, show_rename_confirmation};
pub use crate::dialogs::{SingleChoiceDialogMethods, OkDialog};


// ============================================
// Menu Item Implementations
// ============================================

// Original OnSelect binding
#[skyline::from_offset(0x2466570)]
pub(crate) fn original_on_select(this: &mut BasicMenuItem, method_info: OptionalMethod);

// Custom OnSelect handler - called when cursor moves to item
pub(crate) extern "C" fn custom_on_select(this: &mut BasicMenuItem, method_info: OptionalMethod) {
    // Call original OnSelect first for visual updates
    unsafe {
        original_on_select(this, method_info);
    }

    // Update state machine's highlighted slot and preview if in load mode
    unsafe {
        let idx = this.index as usize;

        // Update state machine
        if let PhotoState::Menu(ref mut ctx) = PHOTO_STATE {
            if ctx.highlighted_slot != idx {
                ctx.highlighted_slot = idx;

                // Preview scene if in load mode
                if ctx.mode == MenuMode::LoadPreset {
                    preview_scene_by_index(idx);
                }
            }
        }
    }
}

// Custom BCall handler - prevents propagation to parent
pub(crate) extern "C" fn custom_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        // Determine transition target based on current menu state
        let (target, extra_buttons) = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            // Only restore camera for Load Scene menu (canceling a preview)
            // Use ctx.original_camera instead of global SESSION.cam_original to preserve photo-mode-start camera
            if ctx.mode == MenuMode::LoadPreset {
                if let Some(original) = ctx.original_camera {
                    SESSION.cam = original;
                    apply_free_cam();
                }
            }

            // Determine where to go based on menu hierarchy
            let target = match parent_menu_for(ctx.mode) {
                Some(parent) => TransitionTarget::ParentMenu(parent),
                None => {
                    if ctx.mode == MenuMode::CharacterControl {
                        TransitionTarget::CharacterControlMode
                    } else {
                        TransitionTarget::FreeCam
                    }
                }
            };

            // Add extra button wait when closing menus (prevents immediate reopen of parent mode)
            let extra = if ctx.mode == MenuMode::CameraControl {
                crate::buttons::OPEN_CAMERA_CTRL.to_mask()
            } else if ctx.mode == MenuMode::CharacterControl {
                crate::buttons::ENTER_CHAR_CONTROL.to_mask()
            } else {
                ButtonMask::empty()
            };

            (target, extra)
        } else {
            // Fallback
            (TransitionTarget::FreeCam, ButtonMask::empty())
        };

        // Transition to waiting for B release (plus any extra buttons)
        let trans_ctx = TransitionContext {
            target,
            waiting_for: ButtonMask::B | extra_buttons,
        };
        PHOTO_STATE = PhotoState::Transition(trans_ctx);
    }
    // Return new() - no action, menu stays open, B press is "consumed"
    BasicMenuResult::new()
}

// Dynamic preset menu item
struct DynamicPresetItem;
impl BasicMenuItemMethods for DynamicPresetItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        get_preset_name_for_item(this.index as usize)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        let item_index = this.index as usize;

        unsafe {
            // Get current menu mode from state
            let is_save_mode = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
                ctx.mode == MenuMode::SavePreset
            } else {
                false
            };

            if is_save_mode {
                // Save mode - [New Scene] is at index 0, existing scenes start at index 1
                if item_index == 0 {
                    // New scene - ask for a name
                    close_preset_menu();
                    PHOTO_STATE = PhotoState::Keyboard(KeyboardContext::for_naming(GLOBAL_FRAME));
                    open_keyboard_for_naming(item_index);
                } else {
                    // Overwrite existing - save directly with current name
                    let scene_index = item_index - 1;
                    let scenes = get_zone_scenes();
                    let name = scenes.get(scene_index)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    save_scene_to_zone(&name, Some(scene_index));
                    close_preset_menu();
                    show_save_confirmation(&name);
                }
            } else {
                // Load mode - load full scene (camera + characters)
                load_scene_by_index(item_index);
                close_menus_and_titlebar();
                // Wait for A release before entering FreeCam (prevents A leaking into CharacterControl)
                PHOTO_STATE = PhotoState::Transition(TransitionContext {
                    target: TransitionTarget::FreeCam,
                    waiting_for: ButtonMask::A,
                });
                show_keyhelp(MenuMode::None);
            }
        }
        BasicMenuResult::close_decide()
    }
}

// ============================================
// Photo Command Menu Items
// ============================================

// Photo Command main menu item
/// Handle a somniel command menu A-press by index.
pub(crate) fn somniel_command_action(index: i32) -> BasicMenuResult {
    match index {
        0 => { close_preset_menu(); open_load_menu(); }
        1 => { close_preset_menu(); open_save_menu(); }
        _ => {}
    }
    BasicMenuResult::se_decide()
}

// Time of Day menu item
struct TimeOfDayItem;
impl BasicMenuItemMethods for TimeOfDayItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, method_info: OptionalMethod) -> &'static Il2CppString {
        crate::time_of_day::tod_get_name(this, method_info)
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, method_info: OptionalMethod) -> BasicMenuItemAttribute {
        crate::time_of_day::tod_build_attributes(this, method_info)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::new();
        }
        change_time_of_day(this.index);
        unsafe {
            close_menus_and_titlebar();
            // Reopen light menu after ToD selection
            PHOTO_STATE = PhotoState::FreeCam;
            crate::light_control::open_light_menu();
        }
        BasicMenuResult::close_decide()
    }
}

// Patch vtable for Photo Command items (simpler - no preview needed)
fn patch_photo_command_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = custom_b_call as *mut u8);
}

fn get_preset_name_for_item(item_index: usize) -> &'static Il2CppString {
    let scenes = get_zone_scenes();
    unsafe {
        let is_save_mode = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            ctx.mode == MenuMode::SavePreset
        } else {
            false
        };

        if is_save_mode {
            if item_index == 0 {
                return Mess::get("MID_PFC_NEW_SCENE");
            } else {
                let scene_index = item_index - 1;
                let name = scenes.get(scene_index)
                    .map(|s| s.name.as_str())
                    .unwrap_or("???");
                if LAST_LOADED_SCENE_INDEX == Some(scene_index) {
                    return format!("{} {}", name, Mess::get("MID_PFC_CURRENT")).into();
                }
                return name.into();
            }
        }

        // Load mode
        let name = scenes.get(item_index)
            .map(|s| s.name.as_str())
            .unwrap_or("???");
        if LAST_LOADED_SCENE_INDEX == Some(item_index) {
            return format!("{} {}", name, Mess::get("MID_PFC_CURRENT")).into();
        }
        name.into()
    }
}

// Helper to patch vtable methods after item creation
fn patch_menu_item_vtable(item: &mut BasicMenuItem) {
    // Patch OnSelect
    item.get_class_mut()
        .get_virtual_method_mut("OnSelect")
        .map(|method| method.method_ptr = custom_on_select as *mut u8);

    // Patch BCall
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = custom_b_call as *mut u8);
}

// Open keyboard for naming a preset
// item_index: 0 = new scene, 1+ = overwrite existing (scene index = item_index - 1)
fn open_keyboard_for_naming(item_index: usize) {
    unsafe {
        let seq = match SESSION.photograph_sequence {
            Some(s) => s,
            None => return,
        };

        // Get initial text based on whether overwriting or new
        let initial_name: &'static Il2CppString = if item_index == 0 {
            // New preset
            "".into()
        } else {
            // Overwriting existing - use its current name
            let scene_index = item_index - 1;
            let scenes = get_zone_scenes();
            if let Some(s) = scenes.get(scene_index) {
                s.name.as_str().into()
            } else {
                "".into()
            }
        };

        let parent = seq as *const _ as *const u8;
        software_keyboard_create_bind(
            parent,
            SCENE_NAME_MAX_LEN,
            initial_name,                 // Pre-fill with current name
            Mess::get("MID_PFC_KB_NAME"), // Header
            "".into(),                    // No subtitle
            0,                            // Normal keyboard
            std::ptr::null(),             // No callback, we'll poll
            None,
        );
        crate::photo_core::track_somniel_child();
    }
}

// ============================================
// Menu Creation
// ============================================

fn create_preset_menu(is_save_mode: bool) {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let mode = if is_save_mode { MenuMode::SavePreset } else { MenuMode::LoadPreset };
        let scenes = get_zone_scenes();
        let num_items = if is_save_mode { scenes.len() + 1 } else { scenes.len() };
        if num_items == 0 { return; }

        let highlighted_slot = if is_save_mode {
            LAST_LOADED_SCENE_INDEX.map_or(0, |i| i + 1)
        } else {
            LAST_LOADED_SCENE_INDEX.unwrap_or(0)
        };

        if let Some(menu) = build_menu::<DynamicPresetItem>(num_items, patch_menu_item_vtable) {
            crate::bindings::basic_menu_set_x(menu, MENU_OFFSETS[MENU_OFFSET_INDEX], None);
            basic_menu_set_select_index(menu, highlighted_slot as i32, None);
            SESSION.preset_menu = Some(menu);

            let mut ctx = MenuContext::new(mode).with_slot(highlighted_slot);
            if !is_save_mode {
                ctx.original_camera = Some(SESSION.cam);
            }
            PHOTO_STATE = PhotoState::Menu(ctx);

            // Titlebar with zone name
            let zone_display = CURRENT_ZONE_DISPLAY.as_ref()
                .or(SESSION.zone.as_ref())
                .map(|s| s.as_str())
                .unwrap_or("Unknown");
            let (title_mid, help_mid) = if is_save_mode {
                ("MID_PFC_TITLE_SAVE", "MID_PFC_HELP_SAVE")
            } else {
                ("MID_PFC_TITLE_LOAD", "MID_PFC_HELP_LOAD")
            };
            let title: &'static Il2CppString = format!("{} - {}", Mess::get(title_mid), zone_display).into();
            let titlebar = titlebar_get_instance(None);
            if !titlebar.is_null() {
                titlebar_open_header(titlebar, title, Mess::get(help_mid), std::ptr::null(), None);
            }

            if !is_save_mode && !scenes.is_empty() {
                preview_scene_by_index(0);
            }
            show_keyhelp(mode);
        }
    }
}

fn open_load_menu() {
    create_preset_menu(false);
}

fn open_save_menu() {
    create_preset_menu(true);
}

fn open_photo_command_menu() {
    unsafe { crate::photo_core::open_command_menu(); }
}

/// Open ToD submenu from light menu (somniel path). Closes light menu first.
pub(crate) fn open_time_of_day_menu_from_light() {
    unsafe {
        // Close light menu
        if let Some(menu) = SESSION.light_menu.take() {
            menu.close_anime_all();
        }
        SESSION.timezone = hub_variable_get_timezone_type(None);
        if let Some(menu) = build_menu::<TimeOfDayItem>(4, patch_photo_command_vtable) {
            crate::bindings::basic_menu_set_x(menu, MENU_OFFSETS[MENU_OFFSET_INDEX], None);
            SESSION.preset_menu = Some(menu);
            PHOTO_STATE = PhotoState::Menu(MenuContext::new(MenuMode::TimeOfDay));
            open_titlebar("MID_PFC_TITLE_TOD", "MID_PFC_HELP_TOD");
            show_keyhelp(MenuMode::TimeOfDay);
        }
    }
}

fn open_camera_control_menu() {
    unsafe { crate::camera_control::open_camera_menu(); }
}

// ============================================
// Character Control
// ============================================

/// Get the active PhotographDisposManager.
/// In kizuna mode: returns KIZUNA.dispos_manager.
/// In normal photo mode: returns SESSION.photograph_sequence.m_dispos_manager.
pub(crate) fn get_active_dispos_manager() -> Option<*const PhotographDisposManager> {
    unsafe {
        if KIZUNA.photo_ready && !crate::state::KIZUNA.dispos_manager.is_null() {
            return Some(crate::state::KIZUNA.dispos_manager as *const PhotographDisposManager);
        }
        let seq = SESSION.photograph_sequence?;
        let manager = seq.m_dispos_manager as *const PhotographDisposManager;
        if manager.is_null() { return None; }
        Some(manager)
    }
}

/// Get the Character component pointer for a slot
pub(crate) fn get_slot_character(slot: usize) -> Option<*const u8> {
    unsafe {
        let manager = get_active_dispos_manager()?;
        let list = dispos_manager_get_dispos_info_list(manager, None)?;
        if slot >= list.len() { return None; }
        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info = *base.add(slot);
        if info.is_null() { return None; }
        let character_cmp = (*info).m_character_cmp;
        if character_cmp.is_null() { return None; }
        Some(character_cmp)
    }
}

// ============================================
// Hooks
// ============================================

/// Hook PhotographCameraController.Update to intercept input
/// v0.17.0: Rewritten using PhotoState state machine
#[unity::hook("App", "PhotographCameraController", "Update")]
pub fn photo_camera_update_hook(this: &PhotographCameraController, method_info: OptionalMethod) {
    let pad = get_instance::<Pad>();
    crate::input::set_current_pad(pad);

    // Always increment global frame counter
    unsafe { GLOBAL_FRAME = GLOBAL_FRAME.wrapping_add(1); }

    // Get button states for transition checks
    let btn_a = pad.npad_state.buttons.a();
    let btn_b = pad.npad_state.buttons.b();
    let btn_x = pad.npad_state.buttons.x();
    let btn_y = pad.npad_state.buttons.y();
    let btn_r3 = pad.npad_state.buttons.stick_r();
    let btn_l3 = pad.npad_state.buttons.stick_l();

    unsafe {
        // Handle state machine
        match &PHOTO_STATE {
            PhotoState::Inactive => {
                // Not in photo mode - pass through to game
                call_original!(this, method_info);
            }

            PhotoState::FreeCam => {
                // Guard: not in photograph mode (character select) → pass through
                if !this.m_is_photograph_mode {
                    call_original!(this, method_info);
                    return;
                }
                crate::photo_core::tick_free_cam(pad);
            }

            PhotoState::CharacterControl => {
                crate::photo_core::tick_char_control(pad);
            }

            PhotoState::Menu(_) | PhotoState::Keyboard(_) |
            PhotoState::Dialog(_) | PhotoState::Restoring(_) => {
                crate::photo_core::tick_menu_active(pad);
            }

            PhotoState::Transition(ctx) => {
                // Keep camera stable during transition
                apply_free_cam();

                // Check if all required buttons are released
                if ctx.waiting_for.all_released(btn_a, btn_b, btn_x, btn_y, btn_r3, btn_l3) {
                    complete_transition(&ctx.target);
                }
            }

            // Kizuna-only states — unreachable in somniel path
            PhotoState::VanillaMenus | PhotoState::AsyncOp(_) => {}
        }
    }
}

/// Handle keyboard result based on purpose
pub(crate) fn handle_keyboard_result(purpose: &KeyboardPurpose, result: &str) {
    unsafe {
        match purpose {
            KeyboardPurpose::NamingNewScene | KeyboardPurpose::OverwritingScene(_) => {
                if !result.is_empty() {
                    let save_index = match purpose {
                        KeyboardPurpose::OverwritingScene(idx) => Some(*idx),
                        _ => None,
                    };
                    save_scene_to_zone(result, save_index);
                    // Show confirmation dialog (sets state to Dialog)
                    show_save_confirmation(result);
                } else {
                    // Return to FreeCam only on cancel
                    PHOTO_STATE = PhotoState::FreeCam;
                    show_keyhelp(MenuMode::None);
                }
            }

            KeyboardPurpose::RenamingScene(scene_index) => {
                if !result.is_empty() {
                    rename_scene_by_index(*scene_index, result);
                    show_rename_confirmation(result);
                } else {
                    // Cancelled - reopen Load menu
                    PHOTO_STATE = PhotoState::FreeCam;
                    open_load_menu();
                }
            }

            KeyboardPurpose::EditingCameraField(field) => {
                crate::camera_control::apply_camera_keyboard_result(field, result);
                PHOTO_STATE = PhotoState::FreeCam;
                open_camera_control_menu();
            }

            KeyboardPurpose::EditingCharacterField(field) => {
                crate::char_control::apply_char_keyboard_result(field, result);
                // Reopen Character Control menu
                PHOTO_STATE = PhotoState::CharacterControl;
                crate::char_control::open_char_control_menu();
            }

            KeyboardPurpose::EditingLightField(field) => {
                crate::light_control::apply_light_keyboard_result(field, result);
                PHOTO_STATE = PhotoState::FreeCam;
                crate::light_control::open_light_menu();
            }

            // Kizuna-only keyboard purposes — unreachable in somniel path
            KeyboardPurpose::NamingSpot | KeyboardPurpose::NamingKizunaScene => {}
        }
    }
}

/// Somniel child-proc lifecycle handler.
/// Called from shared tick_menu_active when ProcInst.m_Child becomes null.
/// Handles Keyboard (read result), Dialog (B-dismiss fallback), Restoring (complete),
/// and Menu (unexpected close recovery).
pub(crate) unsafe fn handle_somniel_child_died() {
    println!("[PhotoMode+] Somniel child proc died, state was: {:?}", PHOTO_STATE);
    match &PHOTO_STATE {
        PhotoState::Keyboard(ctx) => {
            // Keyboard proc died — read result (None = cancelled)
            let result_str = software_keyboard_get_result(None)
                .map(|r| r.to_string())
                .unwrap_or_default();
            println!("[PhotoMode+] Keyboard result: '{}'", result_str);
            handle_keyboard_result(&ctx.purpose, &result_str);
            // handle_keyboard_result sets PHOTO_STATE
        }
        PhotoState::Dialog(ctx) => {
            // Dialog dismissed without vtable callback (B-press).
            // Yes/No/OK callbacks set PHOTO_STATE BEFORE close, so if state is
            // still Dialog when child dies, it means B-dismiss without callback.
            match &ctx.purpose {
                DialogPurpose::ConfirmDeleteScene(_) => {
                    let slot = ctx.highlighted_slot;
                    PHOTO_STATE = PhotoState::Transition(TransitionContext::to_reopen(
                        MenuMode::LoadPreset, slot, None, ButtonMask::empty(),
                    ));
                }
                _ => {
                    // Save/rename confirmation — B just closes them
                    PHOTO_STATE = PhotoState::FreeCam;
                    show_keyhelp(MenuMode::None);
                }
            }
        }
        PhotoState::Restoring(_) => {
            // Restore proc chain completed — child died means all steps done
            PHOTO_STATE = PhotoState::FreeCam;
        }
        PhotoState::Menu(_ctx) => {
            // Menu BCall normally sets state before close.
            // If still Menu when child dies, it's an unexpected close — recover.
            let any_alive = [SESSION.preset_menu, SESSION.camera_menu, SESSION.character_menu,
                crate::state::SESSION.expression_menu, crate::state::SESSION.teleport_menu,
                SESSION.light_menu]
                .iter().any(|m| m.is_some());
            if !any_alive {
                PHOTO_STATE = PhotoState::FreeCam;
                show_keyhelp(MenuMode::None);
            }
        }
        _ => {}
    }
}

/// Complete a transition to the target state
fn complete_transition(target: &TransitionTarget) {
    close_menus_and_titlebar();
    unsafe {
        match target {
            TransitionTarget::FreeCam => {
                PHOTO_STATE = PhotoState::FreeCam;
                show_keyhelp(MenuMode::None);
            }
            TransitionTarget::ParentMenu(parent_mode) => {
                match parent_mode {
                    MenuMode::PhotoCommand => open_photo_command_menu(),
                    _ => {
                        PHOTO_STATE = PhotoState::FreeCam;
                        show_keyhelp(MenuMode::None);
                    }
                }
            }
            TransitionTarget::ReopenMenu { mode, .. } => {
                match mode {
                    MenuMode::LoadPreset => open_load_menu(),
                    MenuMode::CameraControl => open_camera_control_menu(),
                    MenuMode::CharacterControl => crate::char_control::open_char_control_menu(),
                    _ => {
                        PHOTO_STATE = PhotoState::FreeCam;
                        show_keyhelp(MenuMode::None);
                    }
                }
            }
            TransitionTarget::CharacterControlMode => {
                PHOTO_STATE = PhotoState::CharacterControl;
                update_character_control_titlebar();
                show_keyhelp(MenuMode::None);
            }

            // Kizuna-only transition targets — unreachable in somniel path
            _ => {}
        }
    }
}

/// Hook PhotographCameraController.SetCameraParameter to apply our state
#[unity::hook("App", "PhotographCameraController", "SetCameraParameter")]
pub fn photo_camera_set_param_hook(this: &PhotographCameraController, method_info: OptionalMethod) {
    unsafe {
        // If we're in any photo mode state (not Inactive), apply our camera
        if !matches!(PHOTO_STATE, PhotoState::Inactive) {
            // Apply our free camera state instead of the game's
            apply_free_cam();
            return;
        }
    }

    // Normal mode - call original
    call_original!(this, method_info);
}

/// Hook PhotographCameraController.Setup to reset free cam on location change
#[unity::hook("App", "PhotographCameraController", "Setup")]
pub fn photo_camera_setup_hook(
    this: &PhotographCameraController,
    spot: *const u8,           // UnityEngine.GameObject
    dispos_manager: *const u8, // PhotographDisposManager
    method_info: OptionalMethod,
) {
    // Capture zone name from the spot GameObject
    // Note: PhotographTopSequence singleton doesn't exist yet during Setup, so use GameObject name
    unsafe {
        if !spot.is_null() {
            if let Some(name) = object_get_name(spot, None) {
                let zone_name = name.to_string();
                // Strip (Clone) suffix for cleaner storage key
                let clean_name = zone_name.trim_end_matches("(Clone)").trim().to_string();
                SESSION.zone = Some(clean_name);
                // Display name will be set later in StartSequence when we can access localization
                CURRENT_ZONE_DISPLAY = None;
            }
        }

        // Reset free cam state when entering a new photo location
        let is_active = !matches!(PHOTO_STATE, PhotoState::Inactive);
        if is_active || SESSION.cam_initialized {
            SESSION.cam_initialized = false;
            // Don't change PHOTO_STATE here - let StartSequence do that
        }
    }

    // Call original to set up the new location
    call_original!(this, spot, dispos_manager, method_info);
}

/// Hook PhotographSequence::StartSequence to capture reference
#[unity::hook("App", "PhotographSequence", "StartSequence")]
pub fn photograph_start_sequence_hook(this: &'static PhotographSequence, method_info: OptionalMethod) {
    unsafe {
        // Skip for kizuna — resources already loaded, player already hidden
        if KIZUNA.photo_ready {
            println!("[PhotoMode+] StartSequence: skipping for kizuna (resources already loaded)");
            return;
        }
    }

    call_original!(this, method_info);

    unsafe {
        SESSION.photograph_sequence = Some(this);

        // Save original timezone for restore on exit
        let current_tz = hub_variable_get_timezone_type(None);
        SESSION.original_timezone = Some(current_tz);
        SESSION.timezone = current_tz;

        // Get localized zone name using the message ID pattern: PSSMID_{zone_name}
        if CURRENT_ZONE_DISPLAY.is_none() {
            if let Some(ref zone_name) = SESSION.zone {
                // Construct the message ID (e.g., "PSSMID_WeaponShop_front")
                let mid = format!("PSSMID_{}", zone_name);
                let localized = Mess::get(mid.as_str());
                let localized_str = localized.to_string();

                // If localization returns empty or same as MID, fall back to zone name
                if !localized_str.is_empty() && localized_str != mid {
                    CURRENT_ZONE_DISPLAY = Some(localized_str);
                } else {
                    CURRENT_ZONE_DISPLAY = Some(zone_name.clone());
                }
            }
        }

        // Reset sensitivity to default on each photo mode entry
        SESSION.sensitivity = 1.0;

        // Auto-enable free cam when entering photo mode
        init_free_cam();
        // Show free camera key help
        show_keyhelp(MenuMode::None);

        // Set state machine to FreeCam
        PHOTO_STATE = PhotoState::FreeCam;

        // Characters were created via SetupForTalk, which disables GrounderFBBIK.
        // Re-enable IK for all active slots so grounding works immediately.
        for slot in 0..8 {
            if get_slot_character(slot).is_some() {
                crate::char_control::set_slot_foot_ik(slot, true);
            }
        }
    }
}

/// Hook PhotographSequence::EndPhotographModeSequence to block exit when our menu is open
#[unity::hook("App", "PhotographSequence", "EndPhotographModeSequence")]
pub fn end_photograph_mode_hook(this: &PhotographSequence, method_info: OptionalMethod) {
    unsafe {
        // Kizuna path: PMS died → clear pointer, let vanilla navigate via m_ReservedLabel
        if KIZUNA.photo_ready {
            SESSION.photograph_mode_sequence = None;
            println!("[PhotoMode+] EndPhotographModeSequence: kizuna PMS cleared, vanilla navigation");
            call_original!(this, method_info);
            return;
        }

        // Block exit if we're in any state other than FreeCam
        match &PHOTO_STATE {
            PhotoState::FreeCam | PhotoState::Inactive => {
                // Allow exit — clear PMS pointer so we detect re-entry from vanilla menus
                SESSION.photograph_mode_sequence = None;
            }
            _ => {
                return;
            }
        }
    }

    // Normal exit (camera mode -> character select)
    call_original!(this, method_info);
}

/// Hook PhotographSequence::EndSequence to restore timezone when fully exiting photo mode
#[unity::hook("App", "PhotographSequence", "EndSequence")]
pub fn end_sequence_hook(this: &PhotographSequence, method_info: OptionalMethod) {
    unsafe {
        // Restore original timezone if it was changed during photo session
        if let Some(original_tz) = SESSION.original_timezone.take() {
            if original_tz != SESSION.timezone {
                change_time_of_day(original_tz);
            }
        }

        // Restore light rotation if modified
        crate::light_control::restore_light_values();

        // Reset all session state
        SESSION = crate::state::PhotoModeSession::default();
        CURRENT_ZONE_DISPLAY = None;
        LAST_LOADED_SCENE_INDEX = None;
        look_at::SLOT_HEAD_TRANSFORM = [std::ptr::null(); 8];
        crate::char_control::reset_char_control_state();
        crate::photo_core::reset_photo_core_state();

        // Set state machine to Inactive
        PHOTO_STATE = PhotoState::Inactive;
    }

    call_original!(this, method_info);
}

// ============================================
// Cobalt Event: Detect game reset (BackToTitle)
// ============================================

/// Reset all photo mode globals. Called on BackToTitle to prevent stale state after game reset.
pub(crate) unsafe fn reset_all_photo_state() {
    PHOTO_STATE = PhotoState::Inactive;
    SESSION = crate::state::PhotoModeSession::default();
    CURRENT_ZONE_DISPLAY = None;
    LAST_LOADED_SCENE_INDEX = None;
    look_at::SLOT_HEAD_TRANSFORM = [std::ptr::null(); 8];
    crate::char_control::reset_char_control_state();
    crate::photo_core::reset_photo_core_state();
    // Kizuna-specific state
    crate::kizuna_photo::reset_kizuna_state();

    println!("[PhotoMode+] All photo state reset");
}

/// Cobalt system event handler — detects BackToTitle to clean up stale globals.
extern "C" fn on_system_event(event: &cobapi::Event<cobapi::SystemEvent>) {
    if let cobapi::Event::Args(cobapi::SystemEvent::ProcInstJump { label, .. }) = event {
        if *label == 28 {  // MainSequenceLabel::BackToTitle
            println!("[PhotoMode+] BackToTitle detected — cleaning up");
            unsafe { reset_all_photo_state(); }
        }
    }
}

/// Menu X offset positions: far-left, left, center, right, far-right
pub const MENU_OFFSETS: [f32; 5] = [-700.0, -400.0, 0.0, 400.0, 700.0];

/// Current menu offset index (0=far-left, 1=left, 2=center, 3=right, 4=far-right)
pub static mut MENU_OFFSET_INDEX: usize = 2; // default: center

/// Handle L + D-pad/stick left/right to shift menu position.
pub(crate) fn handle_menu_dpad_position() {
    unsafe {
        let pad = get_instance::<Pad>();
        use crate::buttons::MENU_SHIFT_MODIFIER;
        if !MENU_SHIFT_MODIFIER.held(pad) { return; }

        let npad_ptr = &pad.npad_state as *const _ as *const u8;
        let buttons = *(npad_ptr.add(0x08) as *const u64);
        let old_buttons = *(&pad.old_buttons as *const _ as *const u64);
        let (lx, _) = crate::input::get_left_stick(pad);
        let (rx, _) = crate::input::get_right_stick(pad);
        let stick_x = if lx.abs() > rx.abs() { lx } else { rx };

        if let Some(x) = crate::input::compute_menu_offset_shift(buttons, old_buttons, stick_x) {
            for menu in [SESSION.preset_menu, SESSION.camera_menu, SESSION.character_menu, crate::state::SESSION.expression_menu, crate::state::SESSION.teleport_menu].into_iter().flatten() {
                crate::bindings::basic_menu_set_x(menu, x, None);
            }
        }
    }
}

/// Hook PhotographSequence::.ctor to overwrite fields for kizuna photo mode.
/// The original .ctor creates its own DisposManager and CameraController.
/// For kizuna, we replace them with our pre-initialized kizuna objects so that
/// the ProcDesc (built by CreateBind after .ctor returns) uses the kizuna objects.
///
/// PhotographSequence field offsets:
/// - m_ReservedLabel: 0x70
// photograph_sequence_ctor_hook removed — kizuna no longer creates a PhotographSequence.

/// Hook PhotographModeSequence::Tick - custom implementation
/// We handle B (exit), Y (look-at-camera), and photo capture directly.
/// Photo capture uses direct coroutine call on Framework singleton (Option B).
///
/// PhotographModeSequence field offsets (from dump.cs):
/// - m_AllMenuContent: 0x70
/// - m_CameraController: 0x78
/// - m_DisposManager: 0x80
/// - m_IsHelpVisible: 0x88
/// - m_ReservedLabel: 0x8C (enum: Entry=0, Tick=1, Photograph=2, Exit=3)
#[skyline::hook(offset = 0x26941b0)]
pub fn photograph_mode_sequence_tick_hook(this: *const u8, method_info: OptionalMethod) {
    // Field offsets
    const RESERVED_LABEL_OFFSET: usize = 0x8C;
    const LABEL_EXIT: i32 = 3;

    // Button masks — suppress buttons our mod handles so vanilla PMS tick
    // only sees sticks/d-pad/shoulder input (prevents double-processing)
    const L_BUTTON: u64 = 1 << 6;    // 0x40
    const R_BUTTON: u64 = 1 << 7;    // 0x80
    const A_BUTTON: u64 = 1 << 0;    // 0x01
    const B_BUTTON: u64 = 1 << 1;    // 0x02
    const L3_BUTTON: u64 = 1 << 4;   // 0x10
    const R3_BUTTON: u64 = 1 << 5;   // 0x20
    const MINUS_BUTTON: u64 = 1 << 11; // 0x800
    const SUPPRESS_MASK: u64 = L_BUTTON | R_BUTTON | A_BUTTON | B_BUTTON
        | L3_BUTTON | R3_BUTTON | MINUS_BUTTON;

    // Save pad reference for analog stick helpers
    crate::input::set_current_pad(get_instance::<Pad>());

    unsafe {
        // PMS Tick is never used in kizuna mode anymore (no PhotographSequence).
        // This hook only runs for vanilla Somniel photo mode.

        // Track PMS restoration after vanilla menu navigation
        let was_none = SESSION.photograph_mode_sequence.is_none();
        SESSION.photograph_mode_sequence = Some(this);
        if was_none && matches!(&PHOTO_STATE, PhotoState::FreeCam) {
            // Returning from vanilla menus — clean up any active slot highlights
            crate::char_control::hide_all_slot_highlights();
        }

        match &PHOTO_STATE {
            PhotoState::Inactive => {
                // Guard: on field kizuna maps, the DisposManager's m_DisposInfoList
                // (offset 0x10) can be null, causing a crash in IsLoadingCharacter.
                // Skip original tick if the list is uninitialized.
                let dispos_manager = *(this.add(0x80) as *const *const u8);
                if dispos_manager.is_null() { return; }
                let dispos_list = *(dispos_manager.add(0x10) as *const *const u8);
                if dispos_list.is_null() { return; }
                call_original!(this, method_info);
            }
            PhotoState::FreeCam => {
                // Photo capture countdown - wait for menu to close before triggering
                if SESSION.capture_countdown > 0 {
                    SESSION.capture_countdown -= 1;
                    if SESSION.capture_countdown == 0 {
                        println!("[PhotoMode+] Take Photo: countdown reached 0, triggering capture");
                        trigger_photo_capture_direct();
                    }
                    return;
                }

                // Get button state
                let pad = get_instance::<Pad>();
                let buttons = &pad.npad_state.buttons;
                let old_buttons = &pad.old_buttons;

                // B button - exit photo mode (on press, not hold)
                if buttons.b() && !old_buttons.b() {
                    let reserved_label_ptr = this.add(RESERVED_LABEL_OFFSET) as *mut i32;
                    *reserved_label_ptr = LABEL_EXIT;
                    proc_inst_next(this, None);
                    return;
                }

                // Call original with mod-handled buttons masked out so vanilla
                // doesn't double-process MINUS/B/R3/L3/L/R
                let pad_ptr = pad as *const Pad as *mut Pad;
                let buttons_ptr = &(&(*pad_ptr)).npad_state as *const _ as *mut u8;
                let current_buttons_ptr = buttons_ptr.add(0x08) as *mut u64;
                let old_buttons_ptr = (buttons_ptr as *mut u8).add(0x30) as *mut u64;

                let original_buttons = *current_buttons_ptr;
                let original_old_buttons = *old_buttons_ptr;
                *current_buttons_ptr = original_buttons & !SUPPRESS_MASK;
                *old_buttons_ptr = original_old_buttons & !SUPPRESS_MASK;
                // Guard: skip original if DisposManager list is null (field kizuna)
                let dispos_manager = *(this.add(0x80) as *const *const u8);
                let safe = !dispos_manager.is_null() && {
                    let list = *(dispos_manager.add(0x10) as *const *const u8);
                    !list.is_null()
                };
                if safe { call_original!(this, method_info); }
                *current_buttons_ptr = original_buttons;
                *old_buttons_ptr = original_old_buttons;
            }
            PhotoState::CharacterControl | PhotoState::Menu(_) |
            PhotoState::Keyboard(_) | PhotoState::Dialog(_) |
            PhotoState::Restoring(_) => {
                // Blocked — d-pad stepping and menu position now in tick_menu_active
            }
            _ => {
                // Transition — block original
            }
        }
    }
}

// ============================================
// Field Photo Mode — World Map Hook
// ============================================

/// Hook GmapSequence.Tick to intercept R3 for field photo mode.
/// When field photo mode is active, we block the original tick and run our camera.
#[skyline::hook(offset = 0x2b3e140)]
pub fn gmap_sequence_tick_hook(this: &crate::bindings::GmapSequence, method_info: OptionalMethod) {
    // Let field_photo module handle the tick
    if crate::field_photo::field_photo_tick(this) {
        // Field photo mode consumed the tick — don't call original
        return;
    }

    // Normal world map behavior
    call_original!(this, method_info);
}

// ============================================
// All Poses Everywhere — GetPauseGroupNameList Hook
// ============================================

/// Hook PhotographSpotData::GetPauseGroupNameList to return all pose groups
/// for human character slots (0-2), preserving mascot behavior for slot 3.
/// This makes all 171 poses available at every vanilla Somniel photo spot.
///
/// Creates a fresh IL2CPP array on every call instead of caching, because
/// Rust static pointers are invisible to the IL2CPP GC — a cached array can
/// be collected at any time, causing GC write barrier crashes (0x471450).
/// The allocation is cheap (5-element string array).
#[skyline::hook(offset = 0x2809280)]
pub fn get_pause_group_name_list_hook(
    this: *const u8, locator_no: i32, method_info: OptionalMethod,
) -> *const u8 {
    unsafe {
        if locator_no == 3 {
            // Slot 4 (index 3) = mascot (Sommie) — keep vanilla behavior
            return call_original!(this, locator_no, method_info);
        }
        // Return all 5 human pose groups for slots 1-3 (indices 0-2)
        kizuna_photo::create_pause_group_array()
    }
}

// ============================================
// BasicMenu.GetMenuItem Null Guard (Bug A fix)
// ============================================

/// Hook BasicMenu.GetMenuItem to null-guard `this`.
/// When kizuna mode jumps directly to a menu label, Unity's Start() can fire
/// before the proc system's Build() populates m_menuItemList. Callers like
/// CalcCursorMovedPosX dereference the return without checking — returning
/// null early here prevents the crash universally.
#[skyline::hook(offset = 0x2454AE0)]
pub fn basic_menu_get_menu_item_hook(
    this: *const u8, item_index: i32, method_info: OptionalMethod,
) -> *const u8 {
    if this.is_null() {
        return std::ptr::null();
    }
    call_original!(this, item_index, method_info)
}

// ============================================
// Entry Point
// ============================================

#[skyline::main(name = "photo_mode_plus")]
pub fn main() {
    skyline::install_hooks!(
        photo_camera_update_hook,
        photo_camera_set_param_hook,
        photo_camera_setup_hook,
        photograph_start_sequence_hook,
        end_photograph_mode_hook,
        end_sequence_hook,
        photograph_mode_sequence_tick_hook,
        look_at::update_look_hook,
        char_control::setup_pause_hook,
        gmap_sequence_tick_hook,
        kizuna_mode::hub_sequence_persistent_hook,
        kizuna_mode::hub_minimap_update_hook,
        kizuna_mode::get_acc_data_set_hook,
        kizuna_mode::edit_dispos_plus_call_hook,
        kizuna_mode::select_dispos_plus_call_hook,
        kizuna_mode::edit_dispos_bcall_hook,
        kizuna_mode::select_dispos_bcall_hook,
        kizuna_mode::select_dispos_acall_hook,
        get_pause_group_name_list_hook,
        basic_menu_get_menu_item_hook,
    );

    cobapi::register_system_event_handler(on_system_event);

    println!("[PhotoMode+] v{}", env!("CARGO_PKG_VERSION"));
}
