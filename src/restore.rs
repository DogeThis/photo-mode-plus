//! Scene restore functions using the proc system
//! Handles restoring camera + characters from saved presets

use std::collections::HashSet;
use unity::prelude::*;
use engage::proc::{Bindable, ProcInst, ProcVoidMethod, ProcBoolMethod};
use engage::proc::desc::ProcDesc;
use engage::gamedata::Gamedata;
use engage::gamedata::accessory::AccessoryData;
use engage::gamedata::item::ItemData;

use crate::state::{
    FREE_CAM_STATE, CURRENT_TIMEZONE, PHOTOGRAPH_SEQUENCE,
    PENDING_RESTORE_SCENE, PHOTO_STATE,
};
use crate::state_machine::{PhotoState, RestoreContext};
use crate::types::{Vector3, ScenePreset};
use crate::photography::*;
use crate::camera::apply_free_cam;
use crate::time_of_day::change_time_of_day;

/// Index of character being restored (tracked across proc callbacks)
static mut RESTORE_CHARACTER_INDEX: usize = 0;

/// Slot index currently being waited on (for is_loading check)
static mut CURRENT_RESTORE_SLOT: usize = 0;

/// Pending character restore data for proc callbacks
#[derive(Clone)]
pub struct PendingCharacterRestore {
    pub slot: usize,
    pub character_id: String,
    pub pose_name: String,
    pub pose_frame: i32,
    pub body_accessory_aid: Option<String>,
    pub face_accessory_aid: Option<String>,
    pub weapon_iid: Option<String>,
    pub look_at_camera: bool,
}

/// Find a pose by name in the available poses list
pub fn find_pause_by_name(info_ptr: *const PhotographDisposInfo, target_name: &str) -> *const PhotographPauseData {
    unsafe {
        let Some(list) = dispos_info_get_pause_data_list(info_ptr, None) else {
            return std::ptr::null();
        };

        let base = list.as_ptr() as *const *const PhotographPauseData;
        for i in 0..list.len() {
            let pause_ptr = *base.add(i);
            if !pause_ptr.is_null() {
                if let Some(name) = pause_data_get_pause_name(pause_ptr, None) {
                    if name.to_string() == target_name {
                        return pause_ptr;
                    }
                }
            }
        }

        // Fallback: return first pose if target not found
        if list.len() > 0 {
            return *base;
        }

        std::ptr::null()
    }
}

/// Apply camera state from a scene preset
pub fn apply_scene_camera(scene: &ScenePreset) {
    unsafe {
        FREE_CAM_STATE.position = Vector3 {
            x: scene.camera.position[0],
            y: scene.camera.position[1],
            z: scene.camera.position[2],
        };
        FREE_CAM_STATE.euler = Vector3 {
            x: scene.camera.euler[0],
            y: scene.camera.euler[1],
            z: scene.camera.euler[2],
        };
        FREE_CAM_STATE.fov = scene.camera.fov;
        apply_free_cam();
    }
}

/// Hide character slots that aren't used by the scene
pub fn hide_unused_slots(scene: &ScenePreset) {
    unsafe {
        let Some(photo_seq) = PHOTOGRAPH_SEQUENCE else {
            return;
        };

        let manager = photo_seq.m_dispos_manager as *const PhotographDisposManager;
        if manager.is_null() {
            return;
        }

        let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else {
            return;
        };

        let used_slots: HashSet<u8> = scene.characters.iter()
            .map(|c| c.slot)
            .collect();

        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        for slot_idx in 0..list.len() {
            let info_ptr = *base.add(slot_idx);
            if info_ptr.is_null() {
                continue;
            }

            if !used_slots.contains(&(slot_idx as u8)) {
                dispos_info_set_up_character(
                    info_ptr,
                    None,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    false,
                    None,
                );
            }
        }
    }
}

/// Restore a complete scene using the proc system
pub fn restore_scene(scene: &ScenePreset) {
    // Restore time of day first (if different from current)
    unsafe {
        if let Some(target_tod) = scene.time_of_day {
            if target_tod != CURRENT_TIMEZONE && target_tod >= 0 && target_tod <= 3 {
                change_time_of_day(target_tod);
            }
        }
    }

    apply_scene_camera(scene);
    hide_unused_slots(scene);

    if !scene.has_characters() {
        return;
    }

    start_restore_proc(scene);
}

/// Start the proc-based restore sequence
fn start_restore_proc(scene: &ScenePreset) {
    unsafe {
        if matches!(PHOTO_STATE, PhotoState::Restoring(_)) {
            return;
        }

        let Some(photo_seq) = PHOTOGRAPH_SEQUENCE else {
            return;
        };

        let manager = photo_seq.m_dispos_manager as *const PhotographDisposManager;
        if manager.is_null() {
            return;
        }

        PENDING_RESTORE_SCENE = Some(scene.clone());
        RESTORE_CHARACTER_INDEX = 0;

        let char_count = scene.characters.len();
        PHOTO_STATE = PhotoState::Restoring(RestoreContext::new(char_count));

        let mut descs: Vec<&'static mut ProcDesc> = Vec::with_capacity(char_count * 2 + 1);
        let proc_inst = ProcInst::instantiate().unwrap();

        for _i in 0..char_count {
            let restore_method = ProcVoidMethod::<ProcInst>::new(
                None,
                proc_restore_next_character,
            );
            descs.push(ProcDesc::call(restore_method));

            let wait_method = ProcBoolMethod::<ProcInst>::new(
                proc_inst,
                proc_check_still_loading,
            );
            descs.push(ProcDesc::wait_while_true(wait_method));
        }

        let cleanup_method = ProcVoidMethod::<ProcInst>::new(
            None,
            proc_restore_complete,
        );
        descs.push(ProcDesc::call(cleanup_method));
        descs.push(ProcDesc::end());

        let descs_array = Il2CppArray::from_slice(descs).unwrap();
        proc_inst.create_bind(photo_seq, descs_array, "SceneRestoreProc");
    }
}

/// Proc callback: Restore the next character in sequence
pub extern "C" fn proc_restore_next_character(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) {
    unsafe {
        let Some(ref scene) = PENDING_RESTORE_SCENE else {
            return;
        };

        let index = RESTORE_CHARACTER_INDEX;
        if index >= scene.characters.len() {
            return;
        }

        let char_state = &scene.characters[index];
        CURRENT_RESTORE_SLOT = char_state.slot as usize;

        let pending = PendingCharacterRestore {
            slot: char_state.slot as usize,
            character_id: char_state.character_id.clone(),
            pose_name: char_state.pose_name.clone(),
            pose_frame: char_state.pose_frame,
            body_accessory_aid: char_state.body_accessory_aid.clone(),
            face_accessory_aid: char_state.face_accessory_aid.clone(),
            weapon_iid: char_state.weapon_iid.clone(),
            look_at_camera: char_state.look_at_camera,
        };

        restore_single_character(&pending);
        RESTORE_CHARACTER_INDEX += 1;
    }
}

/// Proc callback: Check if the current slot is still loading
/// Returns true while loading (keep waiting), false when done
pub extern "C" fn proc_check_still_loading(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) -> bool {
    unsafe {
        let Some(seq) = PHOTOGRAPH_SEQUENCE else {
            return false;
        };

        let manager = seq.m_dispos_manager as *const PhotographDisposManager;
        if manager.is_null() {
            return false;
        }

        let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else {
            return false;
        };

        let slot = CURRENT_RESTORE_SLOT;
        if slot >= list.len() {
            return false;
        }

        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info_ptr = *base.add(slot);
        if info_ptr.is_null() {
            return false;
        }

        (*info_ptr).m_is_loading_character
    }
}

/// Proc callback: Called when restore sequence is complete
pub extern "C" fn proc_restore_complete(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) {
    unsafe {
        PENDING_RESTORE_SCENE = None;
        RESTORE_CHARACTER_INDEX = 0;
        PHOTO_STATE = PhotoState::FreeCam;
    }
}

/// Restore a single character slot
unsafe fn restore_single_character(pending: &PendingCharacterRestore) {
    let Some(seq) = PHOTOGRAPH_SEQUENCE else {
        return;
    };

    let manager = seq.m_dispos_manager as *const PhotographDisposManager;
    if manager.is_null() {
        return;
    }

    let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else {
        return;
    };

    let slot = pending.slot;
    if slot >= list.len() {
        return;
    }

    let base = list.as_ptr() as *const *const PhotographDisposInfo;
    let info_ptr = *base.add(slot);
    if info_ptr.is_null() {
        return;
    }

    // Clear m_current_character_id to force pause list refresh
    let info_mut = info_ptr as *mut PhotographDisposInfo;
    (*info_mut).m_current_character_id = std::ptr::null();

    // Set m_current_dispos_info on manager
    let manager_mut = manager as *mut PhotographDisposManager;
    (*manager_mut).m_current_dispos_info = info_ptr;

    // Look up accessories and weapon
    let body_acc_ptr = pending.body_accessory_aid.as_ref()
        .and_then(|aid| AccessoryData::get(aid).map(|a| a as *const _))
        .unwrap_or(std::ptr::null());

    let face_acc_ptr = pending.face_accessory_aid.as_ref()
        .and_then(|aid| AccessoryData::get(aid).map(|a| a as *const _))
        .unwrap_or(std::ptr::null());

    let weapon_ptr = pending.weapon_iid.as_ref()
        .and_then(|iid| ItemData::get(iid).map(|i| i as *const _))
        .unwrap_or(std::ptr::null());

    // Call EditDispos
    let char_id_str: &'static Il2CppString = pending.character_id.as_str().into();
    dispos_manager_edit_dispos(
        manager,
        Some(char_id_str),
        std::ptr::null(),
        weapon_ptr,
        body_acc_ptr,
        face_acc_ptr,
        false,
        None,
    );

    // Find and set pose
    let pause_ptr = find_pause_by_name(info_ptr, &pending.pose_name);
    if !pause_ptr.is_null() {
        (*(pause_ptr as *mut PhotographPauseData)).m_anime_frame = pending.pose_frame;
        (*info_mut).m_current_pause_data = pause_ptr;
    }

    // Set weapon and trigger loading
    if !weapon_ptr.is_null() {
        (*info_mut).weapon_data = weapon_ptr;
        dispos_info_setup_weapon(info_ptr, None);
    }

    // Set look-at camera state
    dispos_info_set_is_look_at_camera(info_ptr, pending.look_at_camera, None);
}

/// Preview a scene (camera only)
pub fn preview_scene(scene: &ScenePreset) {
    apply_scene_camera(scene);
}

/// Load a scene (camera + characters)
pub fn load_scene(scene: &ScenePreset) {
    restore_scene(scene);
}
