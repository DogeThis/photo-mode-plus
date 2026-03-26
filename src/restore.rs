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
    SESSION, PENDING_RESTORE_SCENE, PHOTO_STATE,
};
use crate::state_machine::{PhotoState, RestoreContext};
use crate::types::{Vector3, ScenePreset};
use crate::photography::*;
use crate::camera::apply_free_cam;
use crate::time_of_day::change_time_of_day;
use crate::bindings::{
    gameobject_get_transform, transform_set_position, transform_get_euler,
    transform_set_euler,
};

/// Whether the current restore is for kizuna mode (vs somniel photo mode).
static mut RESTORE_IS_KIZUNA: bool = false;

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
    pub position: Option<[f32; 3]>,
    pub rotation_y: Option<f32>,
    pub look_at_target: Option<String>,
    pub expression_override: Option<usize>,
}

/// Index tracking for proc_apply_position callback
static mut APPLY_POSITION_INDEX: usize = 0;

/// Get the active DisposManager — kizuna or somniel depending on context.
unsafe fn get_active_dispos_manager() -> *const PhotographDisposManager {
    if RESTORE_IS_KIZUNA {
        crate::state::KIZUNA.dispos_manager as *const PhotographDisposManager
    } else if let Some(seq) = SESSION.photograph_sequence {
        seq.m_dispos_manager as *const PhotographDisposManager
    } else {
        std::ptr::null()
    }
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

/// Restore time of day and light direction from a scene preset.
/// Shared by both somniel and kizuna restore paths.
pub fn restore_scene_environment(scene: &ScenePreset) {
    unsafe {
        if let Some(target_tod) = scene.time_of_day {
            if target_tod != SESSION.timezone && target_tod >= 0 && target_tod <= 3 {
                change_time_of_day(target_tod);
            }
        }
    }
    if let Some(euler) = scene.light_euler {
        crate::light_control::set_light_euler(euler);
    }
}

/// Apply camera state from a scene preset
pub fn apply_scene_camera(scene: &ScenePreset) {
    unsafe {
        SESSION.cam = (&scene.camera).into();
        apply_free_cam();
    }
}

/// Hide character slots that aren't used by the scene
pub fn hide_unused_slots(scene: &ScenePreset) {
    unsafe {
        let Some(photo_seq) = SESSION.photograph_sequence else {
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
    restore_scene_environment(scene);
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

        let Some(photo_seq) = SESSION.photograph_sequence else {
            return;
        };

        let manager = photo_seq.m_dispos_manager as *const PhotographDisposManager;
        if manager.is_null() {
            return;
        }

        PENDING_RESTORE_SCENE = Some(scene.clone());
        RESTORE_CHARACTER_INDEX = 0;
        APPLY_POSITION_INDEX = 0;

        let char_count = scene.characters.len();
        PHOTO_STATE = PhotoState::Restoring(RestoreContext::new(char_count));

        let mut descs: Vec<&'static mut ProcDesc> = Vec::with_capacity(char_count * 3 + 2);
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

            let apply_pos_method = ProcVoidMethod::<ProcInst>::new(
                None,
                proc_apply_position,
            );
            descs.push(ProcDesc::call(apply_pos_method));
        }

        let cleanup_method = ProcVoidMethod::<ProcInst>::new(
            None,
            proc_restore_complete,
        );
        descs.push(ProcDesc::call(cleanup_method));
        descs.push(ProcDesc::end());

        let descs_array = Il2CppArray::from_slice(descs).unwrap();
        RESTORE_IS_KIZUNA = false;
        proc_inst.create_bind(photo_seq, descs_array, "SceneRestoreProc");
        crate::photo_core::track_somniel_child();
    }
}

/// Start a kizuna scene restore (same proc chain, bound to HubSequence).
pub fn start_kizuna_restore_proc(scene: &ScenePreset) {
    unsafe {
        let manager = crate::state::KIZUNA.dispos_manager as *const PhotographDisposManager;
        if manager.is_null() {
            return;
        }

        let suspend_proc = crate::state::KIZUNA.suspend_proc;
        if suspend_proc.is_null() {
            return;
        }

        restore_scene_environment(scene);
        apply_scene_camera(scene);

        if !scene.has_characters() {
            return;
        }

        PENDING_RESTORE_SCENE = Some(scene.clone());
        RESTORE_CHARACTER_INDEX = 0;
        APPLY_POSITION_INDEX = 0;
        RESTORE_IS_KIZUNA = true;

        let char_count = scene.characters.len();

        let mut descs: Vec<&'static mut ProcDesc> = Vec::with_capacity(char_count * 3 + 2);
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

            let apply_pos_method = ProcVoidMethod::<ProcInst>::new(
                None,
                proc_apply_position,
            );
            descs.push(ProcDesc::call(apply_pos_method));
        }

        let cleanup_method = ProcVoidMethod::<ProcInst>::new(
            None,
            proc_restore_complete,
        );
        descs.push(ProcDesc::call(cleanup_method));
        descs.push(ProcDesc::end());

        let descs_array = Il2CppArray::from_slice(descs).unwrap();
        let parent = &*(suspend_proc as *const ProcInst);
        proc_inst.create_bind(parent, descs_array, "KizunaSceneRestoreProc");
        println!("[PhotoMode+] Started kizuna scene restore proc ({} characters)", char_count);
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
            position: char_state.position,
            rotation_y: char_state.rotation_y,
            look_at_target: char_state.look_at_target.clone(),
            expression_override: char_state.expression_override,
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
        let manager = get_active_dispos_manager();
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

/// Proc callback: Apply position/rotation to the character that just finished loading
pub extern "C" fn proc_apply_position(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) {
    unsafe {
        let Some(ref scene) = PENDING_RESTORE_SCENE else {
            APPLY_POSITION_INDEX += 1;
            return;
        };

        let index = APPLY_POSITION_INDEX;
        if index >= scene.characters.len() {
            APPLY_POSITION_INDEX += 1;
            return;
        }

        let char_state = &scene.characters[index];
        let slot = char_state.slot as usize;

        let manager = get_active_dispos_manager();
        if manager.is_null() {
            APPLY_POSITION_INDEX += 1;
            return;
        }

        let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else {
            APPLY_POSITION_INDEX += 1;
            return;
        };

        if slot >= list.len() {
            APPLY_POSITION_INDEX += 1;
            return;
        }

        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info_ptr = *base.add(slot);
        if info_ptr.is_null() {
            APPLY_POSITION_INDEX += 1;
            return;
        }

        // Apply position if saved
        if let Some(pos) = char_state.position {
            let locator = (*info_ptr).m_locator;
            if !locator.is_null() {
                let transform = gameobject_get_transform(locator, None);
                if !transform.is_null() {
                    transform_set_position(transform, Vector3 { x: pos[0], y: pos[1], z: pos[2] }, None);

                    // Restore foot IK grounding state (default OFF for backward compat
                    // with old scenes that used custom positions without grounding)
                    let grounding = char_state.grounding.unwrap_or(false);
                    crate::char_control::set_slot_foot_ik(slot, grounding);

                    // Update CharacterMove.m_PrevY so LateUpdate doesn't lerp Y back
                    crate::char_control::update_char_move_prev_y(slot, pos[1]);
                }
            }
        }

        // Apply Y rotation if saved
        if let Some(rot_y) = char_state.rotation_y {
            let locator = (*info_ptr).m_locator;
            if !locator.is_null() {
                let transform = gameobject_get_transform(locator, None);
                if !transform.is_null() {
                    let current_euler = transform_get_euler(transform, None);
                    transform_set_euler(transform, Vector3 {
                        x: current_euler.x,
                        y: rot_y,
                        z: current_euler.z,
                    }, None);
                }
            }
        }

        // Apply look-at target if saved
        if let Some(ref look_at_str) = char_state.look_at_target {
            if slot < crate::state::SESSION.slots.len() {
                let target = if look_at_str == "camera_plus" || look_at_str == "camera_free"
                    || look_at_str == "camera_always" || look_at_str == "camera_extra" {
                    Some(crate::types::LookAtTarget::CameraPlus)
                } else if look_at_str == "free" {
                    Some(crate::types::LookAtTarget::Free)
                } else if let Some(n_str) = look_at_str.strip_prefix("char:") {
                    n_str.parse::<usize>().ok().map(crate::types::LookAtTarget::Character)
                } else {
                    None
                };
                crate::state::SESSION.slots[slot].look_at = target;
            }
        }

        // Apply expression override if saved
        if let Some(expr_idx) = char_state.expression_override {
            if slot < crate::state::SESSION.slots.len() {
                crate::state::SESSION.slots[slot].expression_override = Some(expr_idx);
                crate::char_control::apply_expression_override(slot);
            }
        }

        // Keep highlight ring in sync with restored position
        crate::char_control::update_slot_highlight_position_for(slot);

        APPLY_POSITION_INDEX += 1;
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
        // Sync CHAR1 state from the restored locator so entering CharacterControl
        // picks up the correct position/rotation immediately
        crate::char_control::read_char1_state();
        if RESTORE_IS_KIZUNA {
            // Kizuna restore — state transitions back via child-died detection
            // (KizunaState::SceneRestore → FreeCam handled in handle_child_died)
            RESTORE_IS_KIZUNA = false;
            println!("[PhotoMode+] Kizuna scene restore proc complete");
        } else {
            PHOTO_STATE = PhotoState::FreeCam;
        }
    }
}

/// Restore a single character slot
unsafe fn restore_single_character(pending: &PendingCharacterRestore) {
    let manager = get_active_dispos_manager();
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
