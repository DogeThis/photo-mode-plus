#![feature(ptr_sub_ptr)]
#![allow(static_mut_refs)]

// Core modules
pub mod types;
pub mod bindings;
pub mod photography;
pub mod state_machine;  // New: unified state machine
pub mod state;
pub mod camera;
pub mod time_of_day;
pub mod restore;
pub mod scenes;
pub mod math;
pub mod input;

/// Max characters for scene name input (naming + renaming)
const SCENE_NAME_MAX_LEN: i32 = 64;

// Re-export commonly used items from modules
#[allow(deprecated)]  // Allow use of deprecated flags during migration
use crate::state::{
    PHOTO_STATE, FREE_CAM_STATE, FREE_CAM_INITIALIZED, ORIGINAL_CAM_STATE,
    PRESET_MENU, CAMERA_CONTROL_MENU, PHOTOGRAPH_SEQUENCE,
    CURRENT_ZONE, CURRENT_ZONE_DISPLAY, CURRENT_TIMEZONE, ORIGINAL_TIMEZONE,
    LAST_LOADED_SCENE_INDEX, GLOBAL_FRAME, SCENE_PRESETS,
    PHOTO_CAPTURE_COUNTDOWN, PHOTOGRAPH_MODE_SEQUENCE,
};
use crate::state_machine::{PhotoState, MenuContext, KeyboardContext, KeyboardPurpose, DialogContext, DialogPurpose, TransitionContext, TransitionTarget, ButtonMask, parent_menu_for};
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
    basic_dialog_create_bind, basic_dialog_set_text,
    Framework, monobehaviour_start_coroutine,
    photograph_mode_sequence_photograph_coroutine, game_sound_post_event,
    proc_inst_next, proc_inst_bind,
};
use crate::camera::{apply_free_cam, init_free_cam, update_free_cam};
use crate::types::{FreeCamState, Vector3};
use crate::time_of_day::change_time_of_day;
use crate::scenes::{get_zone_scenes, save_scene_to_zone, preview_scene_by_index, load_scene_by_index, load_scene_presets, delete_scene_by_index, rename_scene_by_index};

use engage::{pad::Pad, util::get_instance, mess::Mess};
use unity::prelude::*;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuItemAttribute, BasicMenuResult, BasicMenuMethods};
use engage::proc::{Bindable, ProcInst};
use engage::dialog::yesno::{YesNoDialog, TwoChoiceDialogMethods, BasicDialogItemYes, BasicDialogItemNo};
use unity::system::List;

// ============================================
// Key Help Functions
// ============================================

/// Get the m_AllMenuContent pointer from PhotographSequence
/// PhotographSequence layout: m_AllMenuContent at offset 0x78
fn get_all_menu_content() -> *const u8 {
    unsafe {
        if let Some(seq) = PHOTOGRAPH_SEQUENCE {
            let seq_ptr = seq as *const _ as *const u8;
            *(seq_ptr.add(0x78) as *const *const u8)
        } else {
            std::ptr::null()
        }
    }
}

/// Show key help bar based on current menu mode
/// Hides the photo mode's hardcoded camera key help and shows our custom KHID
fn show_keyhelp(mode: MenuMode) {
    unsafe {
        // CRITICAL: Hide the photo mode's hardcoded camera key help first
        // This is the m_CameraKeyHelp GameObject that overrides our key help
        let all_menu_content = get_all_menu_content();
        if !all_menu_content.is_null() {
            photograph_set_camera_key_help_visible(all_menu_content, false, None);
        }

        // Now set our custom key help
        let khid: &'static Il2CppString = match mode {
            MenuMode::None => "KHID_PFC_FreeCam".into(),  // Our custom free cam controls
            MenuMode::PhotoCommand | MenuMode::LoadPreset | MenuMode::SavePreset | MenuMode::TimeOfDay => "KHID_PFC_PhotoCmd".into(),
            MenuMode::CameraControl => "KHID_PFC_CamCtrl".into(),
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
        let seq = match PHOTOGRAPH_MODE_SEQUENCE {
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
fn close_menus_and_titlebar() {
    unsafe {
        if let Some(menu) = PRESET_MENU.take() {
            menu.close_anime_all();
        }
        if let Some(menu) = CAMERA_CONTROL_MENU.take() {
            menu.close_anime_all();
        }
        let titlebar = titlebar_get_instance(None);
        if !titlebar.is_null() {
            titlebar_close_header(titlebar, None);
        }
    }
}

fn close_preset_menu() {
    close_menus_and_titlebar();
    unsafe {
        PHOTO_STATE = PhotoState::FreeCam;
        show_keyhelp(MenuMode::None);
    }
}

/// Open titlebar with localized title and help strings
fn open_titlebar(title_mid: &str, help_mid: &str) {
    unsafe {
        let titlebar = titlebar_get_instance(None);
        if !titlebar.is_null() {
            titlebar_open_header(titlebar, Mess::get(title_mid), Mess::get(help_mid), std::ptr::null(), None);
        }
    }
}

/// Build a menu with standard boilerplate: content, item list, bind, parent.
/// Returns the created menu, or None if any step fails.
fn build_menu<T: BasicMenuItemMethods>(
    count: usize,
    patch_fn: fn(&mut BasicMenuItem),
) -> Option<&'static BasicMenu<BasicMenuItem>> {
    unsafe {
        let seq = PHOTOGRAPH_SEQUENCE?;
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
        let parent = seq as *const _ as *const ProcInst;
        menu.create_bind(&*parent, descs, "PhotoModePlusMenu");
        menu.bind_parent_menu();
        Some(menu)
    }
}

// ============================================
// Delete Confirmation Dialog
// ============================================

struct DeleteConfirmDialog;
impl TwoChoiceDialogMethods for DeleteConfirmDialog {
    // First choice (top) = No (cancel)
    extern "C" fn on_first_choice(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            let trans_ctx = TransitionContext::to_reopen(
                MenuMode::LoadPreset, 0, None, ButtonMask::A,
            );
            PHOTO_STATE = PhotoState::Transition(trans_ctx);
        }
        BasicMenuResult::new().with_close_this(true)
    }

    // Second choice (bottom) = Yes (delete)
    extern "C" fn on_second_choice(_this: &mut BasicDialogItemNo, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            if let PhotoState::Dialog(ref ctx) = PHOTO_STATE {
                if let DialogPurpose::ConfirmDeleteScene(idx) = ctx.purpose {
                    delete_scene_by_index(idx);
                }
            }

            let trans_ctx = TransitionContext::to_reopen(
                MenuMode::LoadPreset, 0, None, ButtonMask::A,
            );
            PHOTO_STATE = PhotoState::Transition(trans_ctx);
        }
        BasicMenuResult::new().with_close_this(true)
    }
}

fn open_delete_confirmation_dialog(scene_index: usize) {
    unsafe {
        // Close the menu while dialog is open to prevent cursor movement
        if let Some(menu) = PRESET_MENU.take() {
            menu.close_anime_all();
        }

        // Get the highlighted slot before transitioning to dialog state
        let highlighted_slot = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            ctx.highlighted_slot
        } else { 0 };

        // Set state to Dialog
        let dialog_ctx = DialogContext::for_delete(scene_index, highlighted_slot);
        PHOTO_STATE = PhotoState::Dialog(dialog_ctx);

        if let Some(seq) = PHOTOGRAPH_SEQUENCE {
            let scenes = get_zone_scenes();
            if let Some(scene) = scenes.get(scene_index) {
                let message = format!("{} '{}'?", Mess::get("MID_PFC_DLG_DELETE").to_string(), scene.name);
                let no_text = Mess::get("MID_PFC_DLG_NO").to_string();
                let yes_text = Mess::get("MID_PFC_DLG_YES").to_string();
                YesNoDialog::bind::<DeleteConfirmDialog>(seq, message, no_text, yes_text);
            }
        }
    }
}

// ============================================
// Single-Button OK Dialog
// ============================================

/// Trait for single-button dialogs (OK confirmations)
pub trait SingleChoiceDialogMethods {
    extern "C" fn on_ok(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        BasicMenuResult::new().with_close_this(true)
    }
    extern "C" fn on_b_cancel(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        BasicMenuResult::new().with_close_this(true).with_se_cancel(true)
    }
}

/// Single-button OK dialog wrapper
pub struct OkDialog;

impl OkDialog {
    pub fn bind<Methods: SingleChoiceDialogMethods>(
        proc: &impl Bindable,
        message: impl AsRef<str>,
        ok_text: impl AsRef<str>,
    ) {
        // Create the OK button using BasicDialogItemYes (has the confirm styling)
        let ok_item = BasicDialogItemYes::new(ok_text);

        // Patch virtual methods
        ok_item
            .get_class_mut()
            .get_virtual_method_mut("ACall")
            .map(|method| method.method_ptr = Methods::on_ok as _);
        ok_item
            .get_class_mut()
            .get_virtual_method_mut("BCall")
            .map(|method| method.method_ptr = Methods::on_b_cancel as _);

        unsafe {
            // Create a List<BasicMenuItem> with just one item
            let list = List::<BasicMenuItem>::with_capacity(1).expect("Failed to create list");
            // Add the OK item to the list (BasicDialogItemYes is a BasicMenuItem subclass)
            let item_ptr = ok_item as *const BasicDialogItemYes as *const BasicMenuItem;
            list.add(&*item_ptr);

            // Create the dialog
            let proc_ptr = proc as *const _ as *const u8;
            let dialog = basic_dialog_create_bind(proc_ptr, list, None);

            // Set the message text
            if !dialog.is_null() {
                let message_str: &'static Il2CppString = message.as_ref().into();
                basic_dialog_set_text(dialog, message_str, None);
            }
        }
    }
}

// ============================================
// Save Confirmation Dialog (Single OK button)
// ============================================

struct SaveConfirmOkDialog;
impl SingleChoiceDialogMethods for SaveConfirmOkDialog {
    extern "C" fn on_ok(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            // Just close and return to FreeCam - save already complete
            PHOTO_STATE = PhotoState::FreeCam;
            show_keyhelp(MenuMode::None);
        }
        BasicMenuResult::close_decide()
    }

    extern "C" fn on_b_cancel(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            // B button also just closes the confirmation
            PHOTO_STATE = PhotoState::FreeCam;
            show_keyhelp(MenuMode::None);
        }
        BasicMenuResult::new().with_close_this(true).with_se_cancel(true)
    }
}

fn show_save_confirmation(name: &str) {
    unsafe {
        if let Some(seq) = PHOTOGRAPH_SEQUENCE {
            let message = format!("{} '{}'", Mess::get("MID_PFC_DLG_SAVED").to_string(), name);
            let ok_text = Mess::get("MID_PFC_DLG_OK").to_string();
            OkDialog::bind::<SaveConfirmOkDialog>(seq, message, ok_text);
            PHOTO_STATE = PhotoState::Dialog(DialogContext::for_save_confirm());
        }
    }
}

struct RenameConfirmOkDialog;
impl SingleChoiceDialogMethods for RenameConfirmOkDialog {
    extern "C" fn on_ok(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            let trans_ctx = TransitionContext::to_reopen(
                MenuMode::LoadPreset, 0, None, ButtonMask::A,
            );
            PHOTO_STATE = PhotoState::Transition(trans_ctx);
        }
        BasicMenuResult::new().with_close_this(true)
    }

    extern "C" fn on_b_cancel(_this: &mut BasicDialogItemYes, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            let trans_ctx = TransitionContext::to_reopen(
                MenuMode::LoadPreset, 0, None, ButtonMask::A,
            );
            PHOTO_STATE = PhotoState::Transition(trans_ctx);
        }
        BasicMenuResult::new().with_close_this(true).with_se_cancel(true)
    }
}

fn show_rename_confirmation(name: &str) {
    unsafe {
        if let Some(seq) = PHOTOGRAPH_SEQUENCE {
            let message = format!("{} '{}'", Mess::get("MID_PFC_NOTICE_RENAMED").to_string(), name);
            let ok_text = Mess::get("MID_PFC_DLG_OK").to_string();
            OkDialog::bind::<RenameConfirmOkDialog>(seq, message, ok_text);
            PHOTO_STATE = PhotoState::Dialog(DialogContext::for_rename_confirm());
        }
    }
}


// ============================================
// Menu Item Implementations
// ============================================

// Original OnSelect binding
#[skyline::from_offset(0x2466570)]
fn original_on_select(this: &mut BasicMenuItem, method_info: OptionalMethod);

// Custom OnSelect handler - called when cursor moves to item
extern "C" fn custom_on_select(this: &mut BasicMenuItem, method_info: OptionalMethod) {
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
extern "C" fn custom_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        // Determine transition target based on current menu state
        let (target, extra_buttons) = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            // Only restore camera for Load Scene menu (canceling a preview)
            // Use ctx.original_camera instead of global ORIGINAL_CAM_STATE to preserve photo-mode-start camera
            if ctx.mode == MenuMode::LoadPreset {
                if let Some(original) = ctx.original_camera {
                    FREE_CAM_STATE = original;
                    apply_free_cam();
                }
            }

            // Determine where to go based on menu hierarchy
            let target = match parent_menu_for(ctx.mode) {
                Some(parent) => TransitionTarget::ParentMenu(parent),
                None => TransitionTarget::FreeCam,
            };

            // Add R3 to waiting buttons if closing CameraControl (prevents immediate reopen)
            let extra = if ctx.mode == MenuMode::CameraControl {
                ButtonMask::R3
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

// Custom XCall handler for Camera Control menu - resets individual fields to DEFAULT (photo mode start)
extern "C" fn custom_x_call_camera(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        // Only reset for Camera Control menu items
        if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            if ctx.mode != MenuMode::CameraControl {
                return BasicMenuResult::new();
            }
        } else {
            return BasicMenuResult::new();
        }

        // X button resets to ORIGINAL_CAM_STATE (captured when photo mode started)
        let original = match ORIGINAL_CAM_STATE {
            Some(o) => o,
            None => return BasicMenuResult::se_miss(),
        };

        match this.index {
            0 => {
                // Reset all camera values to default
                FREE_CAM_STATE = original;
                // Rebuild all menu items to update display
                if let Some(menu) = CAMERA_CONTROL_MENU {
                    for item in menu.menu_item_list.iter() {
                        item.rebuild_text();
                    }
                }
            }
            1 => {
                FREE_CAM_STATE.position.x = original.position.x;
                this.rebuild_text();
            }
            2 => {
                FREE_CAM_STATE.position.y = original.position.y;
                this.rebuild_text();
            }
            3 => {
                FREE_CAM_STATE.position.z = original.position.z;
                this.rebuild_text();
            }
            4 => {
                FREE_CAM_STATE.euler.x = original.euler.x;
                this.rebuild_text();
            }
            5 => {
                FREE_CAM_STATE.euler.y = original.euler.y;
                this.rebuild_text();
            }
            6 => {
                FREE_CAM_STATE.euler.z = 0.0;  // Roll resets to 0
                this.rebuild_text();
            }
            7 => {
                FREE_CAM_STATE.fov = original.fov;
                this.rebuild_text();
            }
            _ => {
                return BasicMenuResult::new();
            }
        }

        apply_free_cam();
    }
    // Return se_cursor to play sound effect
    BasicMenuResult::se_cursor()
}

// Custom YCall handler for Camera Control menu - resets individual fields to LOADED SCENE
extern "C" fn custom_y_call_camera(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        // Only works for Camera Control menu items
        if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            if ctx.mode != MenuMode::CameraControl {
                return BasicMenuResult::new();
            }
        } else {
            return BasicMenuResult::new();
        }

        // Y button resets to last loaded scene (only works if a scene was loaded)
        let scene_state = if let Some(scene_index) = LAST_LOADED_SCENE_INDEX {
            let scenes = get_zone_scenes();
            scenes.get(scene_index).map(|scene| {
                FreeCamState {
                    position: Vector3 {
                        x: scene.camera.position[0],
                        y: scene.camera.position[1],
                        z: scene.camera.position[2],
                    },
                    euler: Vector3 {
                        x: scene.camera.euler[0],
                        y: scene.camera.euler[1],
                        z: scene.camera.euler[2],
                    },
                    fov: scene.camera.fov,
                    move_speed: FREE_CAM_STATE.move_speed,
                    look_speed: FREE_CAM_STATE.look_speed,
                }
            })
        } else {
            None
        };

        let reset_state = match scene_state {
            Some(state) => state,
            None => return BasicMenuResult::se_miss(),  // Play error sound
        };

        match this.index {
            0 => {
                // Reset all camera values to scene
                FREE_CAM_STATE.position = reset_state.position;
                FREE_CAM_STATE.euler = reset_state.euler;
                FREE_CAM_STATE.fov = reset_state.fov;
                // Rebuild all menu items to update display
                if let Some(menu) = CAMERA_CONTROL_MENU {
                    for item in menu.menu_item_list.iter() {
                        item.rebuild_text();
                    }
                }
            }
            1 => {
                FREE_CAM_STATE.position.x = reset_state.position.x;
                this.rebuild_text();
            }
            2 => {
                FREE_CAM_STATE.position.y = reset_state.position.y;
                this.rebuild_text();
            }
            3 => {
                FREE_CAM_STATE.position.z = reset_state.position.z;
                this.rebuild_text();
            }
            4 => {
                FREE_CAM_STATE.euler.x = reset_state.euler.x;
                this.rebuild_text();
            }
            5 => {
                FREE_CAM_STATE.euler.y = reset_state.euler.y;
                this.rebuild_text();
            }
            6 => {
                FREE_CAM_STATE.euler.z = reset_state.euler.z;
                this.rebuild_text();
            }
            7 => {
                FREE_CAM_STATE.fov = reset_state.fov;
                this.rebuild_text();
            }
            _ => {
                return BasicMenuResult::new();
            }
        }

        apply_free_cam();
    }
    BasicMenuResult::se_cursor()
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
                close_preset_menu();
            }
        }
        BasicMenuResult::close_decide()
    }
}

// ============================================
// Photo Command Menu Items
// ============================================

// Photo Command main menu item
struct PhotoCommandItem;
impl BasicMenuItemMethods for PhotoCommandItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        match this.index {
            0 => Mess::get("MID_PFC_MENU_LOAD"),
            1 => Mess::get("MID_PFC_MENU_SAVE"),
            2 => Mess::get("MID_PFC_MENU_TOD"),
            _ => "???".into(),
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        match this.index {
            0 => {
                // Load Scene - open load submenu
                close_preset_menu();
                open_load_menu();
            }
            1 => {
                // Save Scene - open save submenu (captures camera + characters)
                close_preset_menu();
                open_save_menu();
            }
            2 => {
                // Time of Day - open time submenu
                close_preset_menu();
                open_time_of_day_menu();
            }
            _ => {}
        }
        BasicMenuResult::se_decide()
    }
}

// Time of Day menu item
struct TimeOfDayItem;
impl BasicMenuItemMethods for TimeOfDayItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        let mid = match this.index {
            0 => "MID_PFC_TOD_MORNING",
            1 => "MID_PFC_TOD_DAY",
            2 => "MID_PFC_TOD_EVENING",
            3 => "MID_PFC_TOD_NIGHT",
            _ => return "???".into(),
        };
        Mess::get(mid)
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuItemAttribute {
        unsafe {
            // During BasicMenu::Build, m_index is -1 (not yet assigned).
            // m_fullIndex (private, +4 bytes after index) holds the correct position.
            let item_index = if this.index < 0 {
                *(&this.index as *const i32).offset(1) // read m_fullIndex
            } else {
                this.index
            };
            if item_index == CURRENT_TIMEZONE {
                BasicMenuItemAttribute::Disable
            } else {
                BasicMenuItemAttribute::Enable
            }
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::new();
        }
        change_time_of_day(this.index);
        close_preset_menu();
        BasicMenuResult::close_decide()
    }
}

// Patch vtable for Photo Command items (simpler - no preview needed)
fn patch_photo_command_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = custom_b_call as *mut u8);
}

// Patch vtable for Camera Control items (BCall + XCall for default reset + YCall for scene reset)
fn patch_camera_control_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = custom_b_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("XCall")
        .map(|method| method.method_ptr = custom_x_call_camera as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("YCall")
        .map(|method| method.method_ptr = custom_y_call_camera as *mut u8);
}

// Camera Control menu item
struct CameraControlItem;
impl BasicMenuItemMethods for CameraControlItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        unsafe {
            match this.index {
                0 => {
                    // Show different text based on whether a scene is loaded
                    if LAST_LOADED_SCENE_INDEX.is_some() {
                        Mess::get("MID_PFC_CAM_RESET_XY")
                    } else {
                        Mess::get("MID_PFC_CAM_RESET_X")
                    }
                }
                1 => format!("{} X: {:.4}", Mess::get("MID_PFC_CAM_POS").to_string(), FREE_CAM_STATE.position.x).into(),
                2 => format!("{} Y: {:.4}", Mess::get("MID_PFC_CAM_POS").to_string(), FREE_CAM_STATE.position.y).into(),
                3 => format!("{} Z: {:.4}", Mess::get("MID_PFC_CAM_POS").to_string(), FREE_CAM_STATE.position.z).into(),
                4 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_PITCH").to_string(), FREE_CAM_STATE.euler.x).into(),
                5 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_YAW").to_string(), FREE_CAM_STATE.euler.y).into(),
                6 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_ROLL").to_string(), FREE_CAM_STATE.euler.z).into(),
                7 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_FOV").to_string(), FREE_CAM_STATE.fov).into(),
                8 => Mess::get("MID_PFC_CAM_PHOTO"),
                _ => "???".into(),
            }
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        use crate::types::CameraField;
        unsafe {
            let field: Option<CameraField> = match this.index {
                0 => {
                    // Reset Camera - use X (default) or Y (scene) buttons instead
                    // A button does nothing on this item
                    return BasicMenuResult::new();
                }
                1 => Some(CameraField::PositionX),
                2 => Some(CameraField::PositionY),
                3 => Some(CameraField::PositionZ),
                4 => Some(CameraField::Pitch),
                5 => Some(CameraField::Yaw),
                6 => Some(CameraField::Roll),
                7 => Some(CameraField::FOV),
                8 => {
                    // Take Photo - start capture countdown (5 frames for menu close)
                    PHOTO_CAPTURE_COUNTDOWN = 5;
                    close_preset_menu();
                    return BasicMenuResult::se_decide();
                }
                _ => None,
            };

            // For numerical fields, open keyboard with current value
            if let Some(field) = field {
                let current_value = match field {
                    CameraField::PositionX => FREE_CAM_STATE.position.x,
                    CameraField::PositionY => FREE_CAM_STATE.position.y,
                    CameraField::PositionZ => FREE_CAM_STATE.position.z,
                    CameraField::Pitch => FREE_CAM_STATE.euler.x,
                    CameraField::Yaw => FREE_CAM_STATE.euler.y,
                    CameraField::Roll => FREE_CAM_STATE.euler.z,
                    CameraField::FOV => FREE_CAM_STATE.fov,
                };

                // Get original camera state from current menu context before transitioning
                let original_cam = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
                    ctx.original_camera
                } else {
                    ORIGINAL_CAM_STATE  // Fallback to global
                };

                // Set keyboard state with field being edited
                let kb_ctx = KeyboardContext::for_camera_field(field, GLOBAL_FRAME, original_cam);
                PHOTO_STATE = PhotoState::Keyboard(kb_ctx);

                // Close menu BEFORE opening keyboard (like naming does)
                close_menus_and_titlebar();

                if let Some(seq) = PHOTOGRAPH_SEQUENCE {
                    let initial_text: &'static Il2CppString = format!("{}", current_value).into();
                    let parent = seq as *const _ as *const u8;

                    software_keyboard_create_bind(
                        parent,
                        20,                              // Max 20 characters
                        initial_text,                    // Pre-fill with current value
                        Mess::get("MID_PFC_KB_EDIT"),    // Header
                        "".into(),                       // No subtitle
                        0,                               // Normal keyboard
                        std::ptr::null(),                // No callback, we'll poll
                        None,
                    );
                }
            }
        }
        // Return new() instead of se_decide() to prevent propagation to game's photo menu
        BasicMenuResult::new()
    }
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
                    return format!("{} {}", name, Mess::get("MID_PFC_CURRENT").to_string()).into();
                }
                return name.into();
            }
        }

        // Load mode
        let name = scenes.get(item_index)
            .map(|s| s.name.as_str())
            .unwrap_or("???");
        if LAST_LOADED_SCENE_INDEX == Some(item_index) {
            return format!("{} {}", name, Mess::get("MID_PFC_CURRENT").to_string()).into();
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
        let seq = match PHOTOGRAPH_SEQUENCE {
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
            basic_menu_set_select_index(menu, highlighted_slot as i32, None);
            PRESET_MENU = Some(menu);

            let mut ctx = MenuContext::new(mode).with_slot(highlighted_slot);
            if !is_save_mode {
                ctx.original_camera = Some(FREE_CAM_STATE);
            }
            PHOTO_STATE = PhotoState::Menu(ctx);

            // Titlebar with zone name
            let zone_display = CURRENT_ZONE_DISPLAY.as_ref()
                .or(CURRENT_ZONE.as_ref())
                .map(|s| s.as_str())
                .unwrap_or("Unknown");
            let (title_mid, help_mid) = if is_save_mode {
                ("MID_PFC_TITLE_SAVE", "MID_PFC_HELP_SAVE")
            } else {
                ("MID_PFC_TITLE_LOAD", "MID_PFC_HELP_LOAD")
            };
            let title: &'static Il2CppString = format!("{} - {}", Mess::get(title_mid).to_string(), zone_display).into();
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
    unsafe {
        if let Some(menu) = build_menu::<PhotoCommandItem>(3, patch_photo_command_vtable) {
            PRESET_MENU = Some(menu);
            PHOTO_STATE = PhotoState::Menu(MenuContext::new(MenuMode::PhotoCommand));
            open_titlebar("MID_PFC_TITLE_PHOTO_CMD", "MID_PFC_HELP_SELECT");
            show_keyhelp(MenuMode::PhotoCommand);
        }
    }
}

fn open_time_of_day_menu() {
    unsafe {
        CURRENT_TIMEZONE = hub_variable_get_timezone_type(None);
        if let Some(menu) = build_menu::<TimeOfDayItem>(4, patch_photo_command_vtable) {
            PRESET_MENU = Some(menu);
            PHOTO_STATE = PhotoState::Menu(MenuContext::new(MenuMode::TimeOfDay));
            open_titlebar("MID_PFC_TITLE_TOD", "MID_PFC_HELP_TOD");
            show_keyhelp(MenuMode::TimeOfDay);
        }
    }
}

fn open_camera_control_menu() {
    unsafe {
        if matches!(PHOTO_STATE, PhotoState::Menu(ref ctx) if ctx.mode == MenuMode::CameraControl) {
            return;
        }
        if let Some(menu) = CAMERA_CONTROL_MENU.take() {
            menu.close_anime_all();
        }
        if let Some(menu) = build_menu::<CameraControlItem>(9, patch_camera_control_vtable) {
            CAMERA_CONTROL_MENU = Some(menu);
            let ctx = MenuContext::new(MenuMode::CameraControl)
                .with_camera_backup(FREE_CAM_STATE);
            PHOTO_STATE = PhotoState::Menu(ctx);
            open_titlebar("MID_PFC_TITLE_CAM_CTRL", "MID_PFC_HELP_ADJUST");
            show_keyhelp(MenuMode::CameraControl);
        }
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

    // Always increment global frame counter
    unsafe { GLOBAL_FRAME = GLOBAL_FRAME.wrapping_add(1); }

    // Get button states for transition checks
    let btn_a = pad.npad_state.buttons.a();
    let btn_b = pad.npad_state.buttons.b();
    let btn_x = pad.npad_state.buttons.x();
    let btn_y = pad.npad_state.buttons.y();
    let btn_r3 = pad.npad_state.buttons.stick_r();
    let btn_minus = pad.npad_state.buttons.minus();

    // Edge detection (pressed this frame)
    let pressed_b = btn_b && !pad.old_buttons.b();
    let pressed_x = btn_x && !pad.old_buttons.x();
    let pressed_y = btn_y && !pad.old_buttons.y();
    let pressed_minus = btn_minus && !pad.old_buttons.minus();
    let pressed_r3 = btn_r3 && !pad.old_buttons.stick_r();

    unsafe {
        // Handle state machine
        match &PHOTO_STATE {
            PhotoState::Inactive => {
                // Not in photo mode - pass through to game
                call_original!(this, method_info);
            }

            PhotoState::FreeCam => {
                // If game is not in photograph mode (we're in character select),
                // don't process camera input - just call original
                if !this.m_is_photograph_mode {
                    call_original!(this, method_info);
                    return;
                }

                // Hide game's camera key help
                let all_menu_content = get_all_menu_content();
                if !all_menu_content.is_null() {
                    photograph_set_camera_key_help_visible(all_menu_content, false, None);
                }

                // Check for menu open buttons (also cancels pending photo capture)
                if pressed_minus {
                    PHOTO_CAPTURE_COUNTDOWN = 0;  // Cancel photo capture countdown
                    open_photo_command_menu();
                    return;
                }

                if pressed_r3 {
                    PHOTO_CAPTURE_COUNTDOWN = 0;  // Cancel photo capture countdown
                    open_camera_control_menu();
                    return;
                }

                // Process camera input and apply
                update_free_cam(pad);
            }

            PhotoState::Menu(ctx) => {
                // Keep camera stable while menu is open
                apply_free_cam();

                // Handle X/Y buttons for Load menu (delete/rename)
                if ctx.mode == MenuMode::LoadPreset {
                    if pressed_x {
                        let scene_index = ctx.highlighted_slot;
                        let scenes = get_zone_scenes();
                        if scene_index < scenes.len() {
                            // open_delete_confirmation_dialog sets PHOTO_STATE to Dialog
                            open_delete_confirmation_dialog(scene_index);
                            return;
                        }
                    }

                    if pressed_y {
                        let scene_index = ctx.highlighted_slot;
                        let scenes = get_zone_scenes();
                        if let Some(scene) = scenes.get(scene_index) {
                            // Transition to Keyboard state
                            let kb_ctx = KeyboardContext::for_rename(scene_index, GLOBAL_FRAME);
                            PHOTO_STATE = PhotoState::Keyboard(kb_ctx);

                            close_menus_and_titlebar();

                            // Open keyboard
                            let parent = PHOTOGRAPH_SEQUENCE
                                .map(|s| s as *const _ as *const u8)
                                .unwrap_or(std::ptr::null());
                            software_keyboard_create_bind(
                                parent, SCENE_NAME_MAX_LEN,
                                scene.name.as_str().into(),
                                Mess::get("MID_PFC_KB_RENAME"),
                                Mess::get("MID_PFC_KB_ENTER"),
                                0, std::ptr::null(), None,
                            );
                            return;
                        }
                    }
                }

                // Don't call original - menu handles its own input via vtable
            }

            PhotoState::Keyboard(ctx) => {
                // Keep camera stable while keyboard is open
                apply_free_cam();

                // Poll for keyboard result
                let frame_delta = GLOBAL_FRAME.saturating_sub(ctx.frame_opened);

                if frame_delta > 10 {
                    if let Some(result) = software_keyboard_get_result(None) {
                        let result_str = result.to_string();
                        handle_keyboard_result(&ctx.purpose, &result_str);
                    }
                }
            }

            PhotoState::Dialog(ctx) => {
                // Keep camera stable while dialog is open
                apply_free_cam();

                // Handle B press to cancel delete dialog.
                // YesNoDialog's default BCall closes the dialog UI but doesn't
                // notify our state machine, leaving us stuck in Dialog state.
                if pressed_b {
                    if let DialogPurpose::ConfirmDeleteScene(_) = ctx.purpose {
                        let slot = ctx.highlighted_slot;
                        let trans_ctx = TransitionContext::to_reopen(
                            MenuMode::LoadPreset,
                            slot,
                            None,
                            ButtonMask::B,
                        );
                        PHOTO_STATE = PhotoState::Transition(trans_ctx);
                    }
                }
            }

            PhotoState::Restoring(ctx) => {
                // Keep camera stable during restore
                apply_free_cam();

                // Proc system handles the actual restore
                // Check if complete
                if ctx.is_complete() {
                    PHOTO_STATE = PhotoState::FreeCam;
                }
            }

            PhotoState::Transition(ctx) => {
                // Keep camera stable during transition
                apply_free_cam();

                // Check if all required buttons are released
                if ctx.waiting_for.all_released(btn_a, btn_b, btn_x, btn_y, btn_r3) {
                    complete_transition(&ctx.target);
                }
            }
        }
    }
}

/// Handle keyboard result based on purpose
fn handle_keyboard_result(purpose: &KeyboardPurpose, result: &str) {
    use crate::types::CameraField;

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
                if !result.is_empty() {
                    if let Ok(value) = result.parse::<f32>() {
                        match field {
                            CameraField::PositionX => FREE_CAM_STATE.position.x = value,
                            CameraField::PositionY => FREE_CAM_STATE.position.y = value,
                            CameraField::PositionZ => FREE_CAM_STATE.position.z = value,
                            CameraField::Pitch => FREE_CAM_STATE.euler.x = value,
                            CameraField::Yaw => FREE_CAM_STATE.euler.y = value,
                            CameraField::Roll => FREE_CAM_STATE.euler.z = value,
                            CameraField::FOV => FREE_CAM_STATE.fov = value.clamp(5.0, 150.0),
                        }
                        apply_free_cam();
                    }
                }
                // Reopen Camera Control menu
                PHOTO_STATE = PhotoState::FreeCam;  // Temporary
                open_camera_control_menu();
            }
        }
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
                    _ => {
                        PHOTO_STATE = PhotoState::FreeCam;
                        show_keyhelp(MenuMode::None);
                    }
                }
            }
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
                CURRENT_ZONE = Some(clean_name);
                // Display name will be set later in StartSequence when we can access localization
                CURRENT_ZONE_DISPLAY = None;
            }
        }

        // Reset free cam state when entering a new photo location
        let is_active = !matches!(PHOTO_STATE, PhotoState::Inactive);
        if is_active || FREE_CAM_INITIALIZED {
            FREE_CAM_INITIALIZED = false;
            // Don't change PHOTO_STATE here - let StartSequence do that
        }
    }

    // Call original to set up the new location
    call_original!(this, spot, dispos_manager, method_info);
}

/// Hook PhotographSequence::StartSequence to capture reference
#[unity::hook("App", "PhotographSequence", "StartSequence")]
pub fn photograph_start_sequence_hook(this: &'static PhotographSequence, method_info: OptionalMethod) {
    call_original!(this, method_info);

    unsafe {
        PHOTOGRAPH_SEQUENCE = Some(this);

        // Save original timezone for restore on exit
        let current_tz = hub_variable_get_timezone_type(None);
        ORIGINAL_TIMEZONE = Some(current_tz);
        CURRENT_TIMEZONE = current_tz;

        // Get localized zone name using the message ID pattern: PSSMID_{zone_name}
        if CURRENT_ZONE_DISPLAY.is_none() {
            if let Some(ref zone_name) = CURRENT_ZONE {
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

        // Auto-enable free cam when entering photo mode
        init_free_cam();
        // Show free camera key help
        show_keyhelp(MenuMode::None);

        // Set state machine to FreeCam
        PHOTO_STATE = PhotoState::FreeCam;
    }
}

/// Hook PhotographSequence::EndPhotographModeSequence to block exit when our menu is open
#[unity::hook("App", "PhotographSequence", "EndPhotographModeSequence")]
pub fn end_photograph_mode_hook(this: &PhotographSequence, method_info: OptionalMethod) {
    unsafe {
        // Block exit if we're in any state other than FreeCam
        match &PHOTO_STATE {
            PhotoState::FreeCam | PhotoState::Inactive => {
                // Allow exit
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
        if let Some(original_tz) = ORIGINAL_TIMEZONE.take() {
            if original_tz != CURRENT_TIMEZONE {
                change_time_of_day(original_tz);
            }
        }

        // Clear photo mode state
        PHOTOGRAPH_SEQUENCE = None;
        CURRENT_ZONE = None;
        CURRENT_ZONE_DISPLAY = None;
        FREE_CAM_INITIALIZED = false;
        LAST_LOADED_SCENE_INDEX = None;  // Reset so Y button won't work until a scene is loaded
        ORIGINAL_CAM_STATE = None;       // Will be re-captured on next photo mode start
        PHOTO_CAPTURE_COUNTDOWN = 0;     // Clear any pending capture countdown

        // Set state machine to Inactive
        PHOTO_STATE = PhotoState::Inactive;
    }

    call_original!(this, method_info);
}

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
    use crate::bindings::photograph_dispos_manager_change_is_look_at_camera;

    // Field offsets
    const DISPOS_MANAGER_OFFSET: usize = 0x80;
    const RESERVED_LABEL_OFFSET: usize = 0x8C;
    const LABEL_EXIT: i32 = 3;

    // Button masks for masking out L/R when not capturing
    const L_BUTTON: u64 = 1 << 6;   // 0x40
    const R_BUTTON: u64 = 1 << 7;   // 0x80
    const LR_MASK: u64 = L_BUTTON | R_BUTTON;

    unsafe {
        // Always save the PhotographModeSequence pointer
        PHOTOGRAPH_MODE_SEQUENCE = Some(this);

        match &PHOTO_STATE {
            PhotoState::Inactive => {
                // Not in our control - let game handle everything
                call_original!(this, method_info);
            }
            PhotoState::FreeCam => {
                // Photo capture countdown - wait for menu to close before triggering
                if PHOTO_CAPTURE_COUNTDOWN > 0 {
                    PHOTO_CAPTURE_COUNTDOWN -= 1;
                    if PHOTO_CAPTURE_COUNTDOWN == 0 {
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

                // Y button - toggle look-at-camera (on press, not hold)
                if buttons.y() && !old_buttons.y() {
                    let dispos_manager = *(this.add(DISPOS_MANAGER_OFFSET) as *const *const u8);
                    if !dispos_manager.is_null() {
                        photograph_dispos_manager_change_is_look_at_camera(dispos_manager, None);
                    }
                }

                // For everything else, call original but mask L/R buttons
                // This ensures game state stays consistent but R/L don't trigger photos
                let pad_ptr = pad as *const Pad as *mut Pad;
                let buttons_ptr = &(*pad_ptr).npad_state as *const _ as *mut u8;
                let current_buttons_ptr = buttons_ptr.add(0x08) as *mut u64;

                let original_buttons = *current_buttons_ptr;
                *current_buttons_ptr = original_buttons & !LR_MASK;
                call_original!(this, method_info);
                *current_buttons_ptr = original_buttons;
            }
            _ => {
                // Menu/keyboard/dialog/transition - don't call original
                // This blocks all button detection and keeps the sequence stable
            }
        }
    }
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
    );

    println!("[PhotoMode+] v{}", env!("CARGO_PKG_VERSION"));
}
