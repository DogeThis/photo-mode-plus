//! Scene capture, save, and load functions
//! Handles capturing current scene state and persisting to TOML files

use std::fs;
use std::path::Path;
use unity::prelude::*;

use crate::state::{
    SESSION, SCENE_PRESETS, LAST_LOADED_SCENE_INDEX,
};
use crate::bindings::gameobject_get_transform;
use crate::bindings::{transform_get_position, transform_get_euler};
use crate::types::{CameraState, CharacterState, ScenePreset, ScenePresetFile, PhotoSpot, SpotSlot, SpotSlotType, Vector3};
use crate::photography::*;
use crate::restore::{preview_scene, load_scene};

const SCENES_PATH: &str = "sd:/engage/photo_mode_plus/scenes.toml";

/// Capture current camera state
pub fn capture_camera_state() -> CameraState {
    unsafe { (&SESSION.cam).into() }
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

/// Capture characters from a PhotographDisposManager into CharacterState vec.
/// Shared between somniel (SESSION.photograph_sequence) and kizuna (KIZUNA.dispos_manager).
unsafe fn capture_characters_from_manager(manager: *const PhotographDisposManager) -> Vec<CharacterState> {
    let mut characters = Vec::new();
    if manager.is_null() {
        return characters;
    }

    let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else {
        return characters;
    };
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

        let body_acc = if (*info_ptr).body_acc_data.is_null() { None } else { Some((&(*(*info_ptr).body_acc_data)).aid.to_string()) };
        let face_acc = if (*info_ptr).face_acc_data.is_null() { None } else { Some((&(*(*info_ptr).face_acc_data)).aid.to_string()) };
        let weapon = if (*info_ptr).weapon_data.is_null() { None } else { Some((&(*(*info_ptr).weapon_data)).iid.to_string()) };
        let look_at = (*info_ptr).m_is_look_at_camera;

        // Read locator position/rotation
        let locator = (*info_ptr).m_locator;
        let (position, rotation_y) = if !locator.is_null() {
            let transform = gameobject_get_transform(locator, None);
            if !transform.is_null() {
                let pos = transform_get_position(transform, None);
                let euler = transform_get_euler(transform, None);
                (Some([pos.x, pos.y, pos.z]), Some(euler.y))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        // Read look-at target override
        let look_at_target = if slot_idx < 8 {
            match &SESSION.slots[slot_idx].look_at {
                Some(crate::types::LookAtTarget::CameraPlus) => Some("camera_plus".to_string()),
                Some(crate::types::LookAtTarget::Free) => Some("free".to_string()),
                Some(crate::types::LookAtTarget::Character(n)) => Some(format!("char:{}", n)),
                _ => None, // Camera (default) — omit from save
            }
        } else {
            None
        };

        // Read foot IK grounding state
        let grounding = if slot_idx < 8 {
            Some(crate::state::SESSION.slots[slot_idx].foot_ik)
        } else {
            None
        };

        // Read custom expression override
        let expression_override = if slot_idx < 8 {
            crate::state::SESSION.slots[slot_idx].expression_override
        } else {
            None
        };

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
            position,
            rotation_y,
            look_at_target,
            grounding,
            expression_override,
        });
    }

    characters
}

/// Capture complete scene state (camera + ALL valid character slots)
pub fn capture_current_scene() -> ScenePreset {
    let camera = capture_camera_state();

    let characters = unsafe {
        let manager_ptr = if let Some(seq) = SESSION.photograph_sequence {
            seq.m_dispos_manager as *const PhotographDisposManager
        } else {
            std::ptr::null()
        };
        capture_characters_from_manager(manager_ptr)
    };

    unsafe {
        ScenePreset {
            name: String::new(),
            timestamp: None,
            camera,
            characters,
            time_of_day: Some(SESSION.timezone),
            light_euler: crate::light_control::get_light_euler(),
        }
    }
}

/// Capture current kizuna scene state (camera + characters from KIZUNA.dispos_manager).
pub fn capture_kizuna_scene() -> ScenePreset {
    let camera = capture_camera_state();

    let characters = unsafe {
        let manager = crate::state::KIZUNA.dispos_manager as *const PhotographDisposManager;
        capture_characters_from_manager(manager)
    };

    unsafe {
        ScenePreset {
            name: String::new(),
            timestamp: None,
            camera,
            characters,
            time_of_day: if crate::kizuna_mode::is_tod_allowed() {
                Some(SESSION.timezone)
            } else {
                None
            },
            light_euler: crate::light_control::get_light_euler(),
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

        let zone = match &SESSION.zone {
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

        let zone = match &SESSION.zone {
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
            SESSION.cam_last_scene = Some((&scene.camera).into());
        }
    }
}

/// Delete a scene by index from the current zone
pub fn delete_scene_by_index(index: usize) {
    unsafe {
        if SCENE_PRESETS.is_none() {
            SCENE_PRESETS = Some(load_scene_presets());
        }

        let zone = match &SESSION.zone {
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

        let zone = match &SESSION.zone {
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

// ============================================
// Photo Spot Functions (template save/load)
// ============================================

const SPOTS_BASE_PATH: &str = "sd:/engage/photo_mode_plus/spots";

/// Sanitize a string for use as a filename.
/// Removes characters that are problematic on FAT32/exFAT filesystems.
fn sanitize_filename(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Delete a zone-scoped file by name. Shared by spot and kizuna scene delete.
fn delete_zone_file(name: &str, base_path: &str, type_name: &str) {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return,
        }
    };
    let filename = sanitize_filename(name);
    let path = format!("{}/{}/{}.toml", base_path, zone, filename);
    match fs::remove_file(&path) {
        Ok(()) => println!("[PhotoMode+] Deleted {}: {}", type_name, path),
        Err(e) => println!("[PhotoMode+] Failed to delete {}: {}", type_name, e),
    }
}

/// Rename a zone-scoped TOML file, updating the `name` field inside.
/// Shared by spot and kizuna scene rename.
fn rename_zone_file<T>(old_name: &str, new_name: &str, base_path: &str, type_name: &str)
where
    T: serde::Serialize + serde::de::DeserializeOwned + HasName,
{
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return,
        }
    };
    let old_filename = sanitize_filename(old_name);
    let new_filename = sanitize_filename(new_name);
    if new_filename.is_empty() { return; }
    let old_path = format!("{}/{}/{}.toml", base_path, zone, old_filename);
    let new_path = format!("{}/{}/{}.toml", base_path, zone, new_filename);
    if let Ok(contents) = fs::read_to_string(&old_path) {
        if let Ok(mut item) = toml::from_str::<T>(&contents) {
            item.set_name(new_name);
            if let Ok(toml_str) = toml::to_string_pretty(&item) {
                let _ = fs::write(&new_path, toml_str);
                if old_path != new_path {
                    let _ = fs::remove_file(&old_path);
                }
                println!("[PhotoMode+] Renamed {} '{}' to '{}'", type_name, old_name, new_name);
            }
        }
    }
}

/// Trait for types with a mutable `name` field (ScenePreset, PhotoSpot).
trait HasName {
    fn set_name(&mut self, name: &str);
}

impl HasName for ScenePreset {
    fn set_name(&mut self, name: &str) { self.name = name.to_string(); }
}

impl HasName for PhotoSpot {
    fn set_name(&mut self, name: &str) { self.name = name.to_string(); }
}

/// Capture current state as a photo spot template (camera + slot positions, no character data).
pub fn capture_current_photo_spot() -> PhotoSpot {
    let camera = capture_camera_state();
    let mut slots = Vec::new();

    unsafe {
        let manager = crate::state::KIZUNA.dispos_manager;
        if !manager.is_null() {
            let manager_typed = manager as *const PhotographDisposManager;
            if let Some(list) = dispos_manager_get_dispos_info_list(manager_typed, None) {
                let base = list.as_ptr() as *const *const PhotographDisposInfo;

                for slot_idx in 0..list.len() {
                    let info_ptr = *base.add(slot_idx);
                    if info_ptr.is_null() {
                        continue;
                    }

                    let locator = (*info_ptr).m_locator;
                    if locator.is_null() {
                        continue;
                    }

                    let transform = gameobject_get_transform(locator, None);
                    if transform.is_null() {
                        continue;
                    }

                    let pos = transform_get_position(transform, None);
                    let euler = transform_get_euler(transform, None);

                    slots.push(SpotSlot {
                        index: slot_idx as u8,
                        slot_type: SpotSlotType::default(),
                        position: [pos.x, pos.y, pos.z],
                        rotation_y: euler.y,
                    });
                }
            }
        }
    }

    PhotoSpot {
        name: String::new(),
        camera,
        slots,
    }
}

/// Save a photo spot to the current zone's spots folder.
pub fn save_photo_spot(spot: &PhotoSpot) -> Result<(), String> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => "unknown".to_string(),
        }
    };

    let dir = format!("{}/{}", SPOTS_BASE_PATH, zone);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create dir: {}", e))?;

    let filename = sanitize_filename(&spot.name);
    if filename.is_empty() {
        return Err("Spot name is empty after sanitization".to_string());
    }

    let path = format!("{}/{}.toml", dir, filename);
    let toml_str = toml::to_string_pretty(spot)
        .map_err(|e| format!("Failed to serialize: {}", e))?;
    fs::write(&path, toml_str)
        .map_err(|e| format!("Failed to write: {}", e))?;

    println!("[PhotoMode+] Saved photo spot '{}' to {}", spot.name, path);
    Ok(())
}

/// List photo spot names for the current zone.
/// Returns filenames (without .toml extension) sorted alphabetically.
pub fn list_photo_spots() -> Vec<String> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return Vec::new(),
        }
    };

    let dir = format!("{}/{}", SPOTS_BASE_PATH, zone);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };

    let mut names: Vec<String> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            } else {
                None
            }
        })
        .collect();

    names.sort();
    names
}

/// Load a single photo spot by name from the current zone.
pub fn load_photo_spot(name: &str) -> Option<PhotoSpot> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return None,
        }
    };

    let filename = sanitize_filename(name);
    let path = format!("{}/{}/{}.toml", SPOTS_BASE_PATH, zone, filename);
    let contents = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => {
            println!("[PhotoMode+] load_spot '{}': read failed: {}", filename, e);
            return None;
        }
    };
    match toml::from_str(&contents) {
        Ok(spot) => Some(spot),
        Err(e) => {
            println!("[PhotoMode+] load_spot '{}': parse failed: {}", filename, e);
            None
        }
    }
}

/// Delete a photo spot by cached index.
pub fn delete_spot_by_index(idx: usize) {
    let names = crate::state::KIZUNA_SPOT_NAMES.lock().unwrap();
    if idx >= names.len() { return; }
    let name = names[idx].clone();
    drop(names);
    delete_photo_spot(&name);
}

/// Delete a photo spot by name from the current zone.
pub fn delete_photo_spot(name: &str) {
    delete_zone_file(name, SPOTS_BASE_PATH, "photo spot");
}

/// Rename a photo spot by cached index.
pub fn rename_spot_by_index(idx: usize, new_name: &str) {
    let names = crate::state::KIZUNA_SPOT_NAMES.lock().unwrap();
    if idx >= names.len() { return; }
    let old_name = names[idx].clone();
    drop(names);
    rename_zone_file::<PhotoSpot>(&old_name, new_name, SPOTS_BASE_PATH, "photo spot");
}

/// Rename a photo spot file on disk.
pub fn rename_photo_spot(old_name: &str, new_name: &str) {
    rename_zone_file::<PhotoSpot>(old_name, new_name, SPOTS_BASE_PATH, "photo spot");
}

/// Apply camera state from a photo spot (immediate, no waiting).
pub fn apply_spot_camera(spot: &PhotoSpot) {
    use crate::camera::apply_free_cam;

    unsafe {
        SESSION.cam = (&spot.camera).into();
        apply_free_cam();
    }
    println!("[PhotoMode+] Applied spot camera: '{}'", spot.name);
}



/// Apply slot locator + character positions from a photo spot.
/// Called by the apply proc AFTER character loading is confirmed complete.
pub fn apply_spot_positions(spot: &PhotoSpot) {
    use crate::bindings::{transform_set_position, transform_set_euler};

    unsafe {
        let manager = crate::state::KIZUNA.dispos_manager;
        if manager.is_null() {
            return;
        }

        let manager_typed = manager as *const PhotographDisposManager;
        let list = match dispos_manager_get_dispos_info_list(manager_typed, None) {
            Some(l) => l,
            None => return,
        };
        let base = list.as_ptr() as *const *const PhotographDisposInfo;

        for slot in &spot.slots {
            let idx = slot.index as usize;
            if idx >= list.len() {
                continue;
            }

            let info_ptr = *base.add(idx);
            if info_ptr.is_null() {
                continue;
            }

            let locator = (*info_ptr).m_locator;
            if locator.is_null() {
                continue;
            }

            let transform = gameobject_get_transform(locator, None);
            if transform.is_null() {
                continue;
            }

            let new_pos = Vector3 {
                x: slot.position[0],
                y: slot.position[1],
                z: slot.position[2],
            };

            // Use saved Y position directly — spots store exact positions, no raycast needed.
            // Raycasting here caused characters to snap to the floor when the spot
            // was saved on a platform or at a different elevation.

            // Set locator transform
            transform_set_position(transform, new_pos, None);

            let current_euler = transform_get_euler(transform, None);
            transform_set_euler(
                transform,
                crate::types::Vector3 {
                    x: current_euler.x,
                    y: slot.rotation_y,
                    z: current_euler.z,
                },
                None,
            );

            // Also set CHARACTER transform (CharacterMove reads from character, not locator)
            let character_cmp = (*info_ptr).m_character_cmp;
            if !character_cmp.is_null() {
                let char_go = crate::bindings::component_get_gameobject(character_cmp, None);
                if !char_go.is_null() {
                    let char_transform = gameobject_get_transform(char_go, None);
                    if !char_transform.is_null() {
                        transform_set_position(char_transform, new_pos, None);
                    }
                }
            }

            // Disable foot IK for restored positions
            crate::char_control::set_slot_foot_ik(idx, false);
            crate::char_control::update_char_move_prev_y(idx, new_pos.y);
            // Sync highlight ring to new position
            crate::char_control::update_slot_highlight_position_for(idx);
        }

        // Update CHAR1 state if current control slot was affected
        let control_slot = crate::state::SESSION.char_slot;
        if spot.slots.iter().any(|s| s.index as usize == control_slot) {
            crate::char_control::read_char1_state();
        }
    }

    println!("[PhotoMode+] Applied spot positions: '{}'", spot.name);
}

// ============================================
// Kizuna Scene Preset Functions (per-zone file-based)
// ============================================

const KIZUNA_SCENES_BASE_PATH: &str = "sd:/engage/photo_mode_plus/scenes";

/// Save a kizuna scene preset to the current zone's scenes folder.
pub fn save_kizuna_scene(scene: &ScenePreset) -> Result<(), String> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => "unknown".to_string(),
        }
    };

    let dir = format!("{}/{}", KIZUNA_SCENES_BASE_PATH, zone);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create dir: {}", e))?;

    let filename = sanitize_filename(&scene.name);
    if filename.is_empty() {
        return Err("Scene name is empty after sanitization".to_string());
    }

    let path = format!("{}/{}.toml", dir, filename);
    let toml_str = toml::to_string_pretty(scene)
        .map_err(|e| format!("Failed to serialize: {}", e))?;
    fs::write(&path, toml_str)
        .map_err(|e| format!("Failed to write: {}", e))?;

    println!("[PhotoMode+] Saved kizuna scene '{}' to {}", scene.name, path);
    Ok(())
}

/// List kizuna scene names for the current zone.
/// Returns filenames (without .toml extension) sorted alphabetically.
pub fn list_kizuna_scenes() -> Vec<String> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return Vec::new(),
        }
    };

    let dir = format!("{}/{}", KIZUNA_SCENES_BASE_PATH, zone);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };

    let mut names: Vec<String> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            } else {
                None
            }
        })
        .collect();

    names.sort();
    names
}

/// Load a single kizuna scene by name from the current zone.
pub fn load_kizuna_scene(name: &str) -> Option<ScenePreset> {
    let zone = unsafe {
        match &SESSION.zone {
            Some(z) => z.clone(),
            None => return None,
        }
    };

    let filename = sanitize_filename(name);
    let path = format!("{}/{}/{}.toml", KIZUNA_SCENES_BASE_PATH, zone, filename);
    let contents = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => {
            println!("[PhotoMode+] load_kizuna_scene '{}': read failed: {}", filename, e);
            return None;
        }
    };
    match toml::from_str(&contents) {
        Ok(scene) => Some(scene),
        Err(e) => {
            println!("[PhotoMode+] load_kizuna_scene '{}': parse failed: {}", filename, e);
            None
        }
    }
}

/// Delete a kizuna scene by cached index.
pub fn delete_kizuna_scene_by_index(idx: usize) {
    let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
    if idx >= names.len() { return; }
    let name = names[idx].clone();
    drop(names);
    delete_kizuna_scene(&name);
}

/// Rename a kizuna scene by cached index.
pub fn rename_kizuna_scene_by_index(idx: usize, new_name: &str) {
    let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
    if idx >= names.len() { return; }
    let old_name = names[idx].clone();
    drop(names);
    rename_zone_file::<ScenePreset>(&old_name, new_name, KIZUNA_SCENES_BASE_PATH, "kizuna scene");
}

/// Delete a kizuna scene by name from the current zone.
pub fn delete_kizuna_scene(name: &str) {
    delete_zone_file(name, KIZUNA_SCENES_BASE_PATH, "kizuna scene");
}

// ============================================
// Photo Spot Apply Proc (wait for loading, then apply positions)
// ============================================

use engage::proc::{ProcInst, ProcVoidMethod, ProcBoolMethod};
use engage::proc::desc::ProcDesc;

/// Proc callback: check if any character is still loading.
/// Returns true while loading (keep waiting), false when done.
pub extern "C" fn proc_spot_check_loading(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) -> bool {
    unsafe {
        let manager = crate::state::KIZUNA.dispos_manager;
        if manager.is_null() {
            return false;
        }
        crate::bindings::dispos_manager_is_loading_character(manager, None)
    }
}

/// Proc callback: apply all slot positions from the pending spot.
pub extern "C" fn proc_spot_apply_positions(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) {
    let pending = crate::state::KIZUNA_PENDING_SPOT_APPLY.lock().unwrap();
    if let Some(ref spot) = *pending {
        apply_spot_positions(spot);
    }
}

/// Proc callback: cleanup after spot apply completes.
pub extern "C" fn proc_spot_complete(
    _this: &'static mut ProcInst,
    _method_info: OptionalMethod,
) {
    let mut pending = crate::state::KIZUNA_PENDING_SPOT_APPLY.lock().unwrap();
    let name = pending.as_ref().map(|s| s.name.clone()).unwrap_or_default();
    *pending = None;
    println!("[PhotoMode+] Spot apply proc complete: '{}'", name);
}

/// Start the proc-based photo spot apply.
/// Camera is already applied; this waits for loading then applies positions.
/// Binds as child of the given ProcInst parent (HubSequence in kizuna).
pub fn start_spot_apply_proc(parent: &ProcInst) {
    use engage::proc::Bindable;

    if crate::state::KIZUNA_PENDING_SPOT_APPLY.lock().unwrap().is_none() {
        return;
    }

    let proc_inst = ProcInst::instantiate().unwrap();

    let wait_method = ProcBoolMethod::<ProcInst>::new(
        proc_inst,
        proc_spot_check_loading,
    );
    let apply_method = ProcVoidMethod::<ProcInst>::new(
        None,
        proc_spot_apply_positions,
    );
    let complete_method = ProcVoidMethod::<ProcInst>::new(
        None,
        proc_spot_complete,
    );

    let descs = vec![
        ProcDesc::wait_while_true(wait_method),
        ProcDesc::call(apply_method),
        ProcDesc::call(complete_method),
        ProcDesc::end(),
    ];

    let descs_array = Il2CppArray::from_slice(descs).unwrap();
    proc_inst.create_bind(parent, descs_array, "SpotApplyProc");
    println!("[PhotoMode+] Started spot apply proc");
}
