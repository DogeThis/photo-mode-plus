//! Dialog abstractions and somniel-specific dialog instances.
//!
//! Provides `SingleChoiceDialogMethods` trait and `OkDialog` wrapper for single-button
//! confirmation dialogs, plus delete/save/rename confirmation dialogs for somniel photo mode.

use crate::state::{SESSION, PHOTO_STATE};
use crate::state_machine::{PhotoState, TransitionContext, DialogContext, ButtonMask};
use crate::types::MenuMode;
use crate::bindings::{basic_dialog_create_bind, basic_dialog_set_text};
use crate::scenes::{get_zone_scenes, delete_scene_by_index};
use crate::show_keyhelp;
use engage::mess::Mess;
use engage::menu::{BasicMenuItem, BasicMenuResult};
use engage::proc::Bindable;
use engage::dialog::yesno::{YesNoDialog, TwoChoiceDialogMethods, BasicDialogItemYes, BasicDialogItemNo};
use unity::prelude::*;
use unity::system::List;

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
                if let crate::state_machine::DialogPurpose::ConfirmDeleteScene(idx) = ctx.purpose {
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

pub(crate) fn open_delete_confirmation_dialog(scene_index: usize) {
    unsafe {
        // Close the menu while dialog is open to prevent cursor movement
        if let Some(menu) = SESSION.preset_menu.take() {
            menu.close_anime_all();
        }

        // Get the highlighted slot before transitioning to dialog state
        let highlighted_slot = if let PhotoState::Menu(ref ctx) = PHOTO_STATE {
            ctx.highlighted_slot
        } else { 0 };

        // Set state to Dialog
        let dialog_ctx = DialogContext::for_delete(scene_index, highlighted_slot);
        PHOTO_STATE = PhotoState::Dialog(dialog_ctx);

        if let Some(seq) = SESSION.photograph_sequence {
            let scenes = get_zone_scenes();
            if let Some(scene) = scenes.get(scene_index) {
                let message = format!("{} '{}'?", Mess::get("MID_PFC_DLG_DELETE"), scene.name);
                let no_text = Mess::get("MID_PFC_DLG_NO").to_string();
                let yes_text = Mess::get("MID_PFC_DLG_YES").to_string();
                YesNoDialog::bind::<DeleteConfirmDialog>(seq, message, no_text, yes_text);
                crate::photo_core::track_somniel_child();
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

pub(crate) fn show_save_confirmation(name: &str) {
    unsafe {
        if let Some(seq) = SESSION.photograph_sequence {
            let message = format!("{} '{}'", Mess::get("MID_PFC_DLG_SAVED"), name);
            let ok_text = Mess::get("MID_PFC_DLG_OK").to_string();
            OkDialog::bind::<SaveConfirmOkDialog>(seq, message, ok_text);
            PHOTO_STATE = PhotoState::Dialog(DialogContext::for_save_confirm());
            crate::photo_core::track_somniel_child();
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

    extern "C" fn on_b_cancel(this: &mut BasicDialogItemYes, method_info: OptionalMethod) -> BasicMenuResult {
        // Same behavior as OK — reopen Load menu either way
        Self::on_ok(this, method_info)
    }
}

pub(crate) fn show_rename_confirmation(name: &str) {
    unsafe {
        if let Some(seq) = SESSION.photograph_sequence {
            let message = format!("{} '{}'", Mess::get("MID_PFC_NOTICE_RENAMED"), name);
            let ok_text = Mess::get("MID_PFC_DLG_OK").to_string();
            OkDialog::bind::<RenameConfirmOkDialog>(seq, message, ok_text);
            PHOTO_STATE = PhotoState::Dialog(DialogContext::for_rename_confirm());
            crate::photo_core::track_somniel_child();
        }
    }
}
