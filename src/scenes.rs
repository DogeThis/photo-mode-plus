//! Scene capture, save, and load functions
//! Handles capturing current scene state and persisting to TOML files

use std::fs;
use std::path::Path;
use unity::prelude::*;

use crate::state::{
    FREE_CAM_STATE, CURRENT_TIMEZONE, PHOTOGRAPH_SEQUENCE,
    CURRENT_ZONE, SCENE_PRESETS, LAST_LOADED_SCENE_INDEX,
};
use crate::types::{CameraState, CharacterState, ScenePreset, ScenePresetFile};
use crate::photography::*;
use crate::restore::{preview_scene, load_scene};

const SCENES_PATH: &str = "sd:/engage/photo_mode_plus/scenes.toml";

/// Capture current camera state
pub fn capture_camera_state() -> CameraState {
    unsafe {
        CameraState {
            position: [FREE_CAM_STATE.position.x, FREE_CAM_STATE.position.y, FREE_CAM_STATE.position.z],
            euler: [FREE_CAM_STATE.euler.x, FREE_CAM_STATE.euler.y, FREE_CAM_STATE.euler.z],
            fov: FREE_CAM_STATE.fov,
        }
    }
}


/// Read an Il2CppString pointer, returning None if null
unsafe fn il2cpp_string(ptr: *const Il2CppString) -> Option<String> {
    if ptr.is_null() { None } else { Some((*ptr).to_string()) }
}

/// Check if a DisposInfo slot has a valid, fully-loaded character
unsafe fn is_slot_valid(slot_ptr: *const u8) -> bool {
    if slot_ptr.is_null() {
        return false;
    }

    let is_loading = *(slot_ptr.add(0x70) as *const bool);
    if is_loading {
        return false;
    }

    let character_cmp = *(slot_ptr.add(0x90) as *const *const u8);
    if character_cmp.is_null() {
        return false;
    }

    let character_type = *(slot_ptr.add(0x88) as *const i32);
    if character_type == 0 {
        return false;
    }

    true
}

/// Capture complete scene state (camera + ALL valid character slots)
pub fn capture_current_scene() -> ScenePreset {
    let camera = capture_camera_state();
    let mut characters = Vec::new();

    unsafe {
        let manager_ptr = if let Some(seq) = PHOTOGRAPH_SEQUENCE {
            seq.m_dispos_manager as *const PhotographDisposManager
        } else {
            std::ptr::null()
        };

        if !manager_ptr.is_null() {
            if let Some(list) = dispos_manager_get_dispos_info_list(manager_ptr, None) {
                let base = list.as_ptr() as *const *const PhotographDisposInfo;

                for slot_idx in 0..list.len() {
                    let info_ptr = *base.add(slot_idx);
                    if info_ptr.is_null() {
                        continue;
                    }

                    let slot_ptr = info_ptr as *const u8;
                    if !is_slot_valid(slot_ptr) {
                        continue;
                    }

                    let char_id_ptr = (*info_ptr).m_current_character_id;
                    let char_id = match il2cpp_string(char_id_ptr) {
                        Some(id) if !id.is_empty() => id,
                        _ => continue,
                    };

                    let pause_data_ptr = (*info_ptr).m_current_pause_data;
                    let (pose_name, pose_frame, face_anime) = if !pause_data_ptr.is_null() {
                        let pose_name = il2cpp_string((*pause_data_ptr).m_pause_name)
                            .unwrap_or_default();
                        let pose_frame = (*pause_data_ptr).m_anime_frame;
                        let face_anime = il2cpp_string((*pause_data_ptr).m_face_anime)
                            .unwrap_or_else(|| "Normal".to_string());
                        (pose_name, pose_frame, face_anime)
                    } else {
                        (String::new(), 0, "Normal".to_string())
                    };

                    let body_acc = if (*info_ptr).body_acc_data.is_null() { None } else { Some((*(*info_ptr).body_acc_data).aid.to_string()) };
                    let face_acc = if (*info_ptr).face_acc_data.is_null() { None } else { Some((*(*info_ptr).face_acc_data).aid.to_string()) };
                    let weapon = if (*info_ptr).weapon_data.is_null() { None } else { Some((*(*info_ptr).weapon_data).iid.to_string()) };
                    let look_at = (*info_ptr).m_is_look_at_camera;

                    characters.push(CharacterState {
                        slot: slot_idx as u8,
                        character_id: char_id,
                        pose_name,
                        pose_frame,
                        face_anime,
                        body_accessory_aid: body_acc,
                        face_accessory_aid: face_acc,
                        weapon_iid: weapon,
                        look_at_camera: look_at,
                    });
                }
            }
        }

        ScenePreset {
            name: String::new(),
            timestamp: None,
            camera,
            characters,
            time_of_day: Some(CURRENT_TIMEZONE),
        }
    }
}

/// Load scene presets from disk
pub fn load_scene_presets() -> ScenePresetFile {
    if let Ok(contents) = fs::read_to_string(SCENES_PATH) {
        if let Ok(file) = toml::from_str::<ScenePresetFile>(&contents) {
            return file;
        }
    }
    ScenePresetFile::default()
}

/// Save scene presets to disk
pub fn save_scene_presets(presets: &ScenePresetFile) {
    let toml_str = match toml::to_string_pretty(presets) {
        Ok(s) => s,
        Err(_) => return,
    };

    if let Some(parent) = Path::new(SCENES_PATH).parent() {
        let _ = fs::create_dir_all(parent);
    }

    let _ = fs::write(SCENES_PATH, toml_str);
}

/// Get scenes for the current zone
pub fn get_zone_scenes() -> Vec<ScenePreset> {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let zone = match &CURRENT_ZONE {
            Some(z) => z.clone(),
            None => return Vec::new(),
        };

        if let Some(ref presets) = SCENE_PRESETS {
            presets.zones.get(&zone).cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    }
}

/// Save current scene to the current zone
pub fn save_scene_to_zone(name: &str, index: Option<usize>) {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let zone = match &CURRENT_ZONE {
            Some(z) => z.clone(),
            None => return,
        };

        let mut scene = capture_current_scene();
        scene.name = name.to_string();

        if let Some(ref mut presets) = SCENE_PRESETS {
            let zone_scenes = presets.zones.entry(zone).or_insert_with(Vec::new);

            match index {
                Some(idx) if idx < zone_scenes.len() => {
                    zone_scenes[idx] = scene;
                }
                _ => {
                    zone_scenes.push(scene);
                }
            }

            save_scene_presets(presets);
        }
    }
}

/// Preview a scene by index (camera only)
pub fn preview_scene_by_index(index: usize) {
    let scenes = get_zone_scenes();
    if let Some(scene) = scenes.get(index) {
        preview_scene(scene);
    }
}

/// Load a scene by index (camera + characters)
pub fn load_scene_by_index(index: usize) {
    let scenes = get_zone_scenes();
    if let Some(scene) = scenes.get(index) {
        load_scene(scene);
        unsafe {
            LAST_LOADED_SCENE_INDEX = Some(index);
        }
    }
}

/// Delete a scene by index from the current zone
pub fn delete_scene_by_index(index: usize) {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let zone = match &CURRENT_ZONE {
            Some(z) => z.clone(),
            None => return,
        };

        if let Some(ref mut presets) = SCENE_PRESETS {
            if let Some(zone_scenes) = presets.zones.get_mut(&zone) {
                if index < zone_scenes.len() {
                    zone_scenes.remove(index);
                    save_scene_presets(presets);
                }
            }
        }
    }
}

/// Rename a scene by index in the current zone
pub fn rename_scene_by_index(index: usize, new_name: &str) {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let zone = match &CURRENT_ZONE {
            Some(z) => z.clone(),
            None => return,
        };

        if let Some(ref mut presets) = SCENE_PRESETS {
            if let Some(zone_scenes) = presets.zones.get_mut(&zone) {
                if index < zone_scenes.len() {
                    zone_scenes[index].name = new_name.to_string();
                    save_scene_presets(presets);
                }
            }
        }
    }
}
