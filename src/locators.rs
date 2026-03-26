//! Locator discovery and hopping — hub map teleport points.
//!
//! Extracted from kizuna_photo.rs (Step 6 of file reorganization).
//! Discovers locator GameObjects from HubGroup and provides hop navigation.

use unity::prelude::*;
use unity::il2cpp::class::Il2CppClass;

use crate::bindings::{
    gameobject_get_transform, gameobject_find, gameobject_ctor_with_name,
    transform_get_position, transform_set_position,
    transform_get_euler, transform_get_child_count, transform_get_child,
    transform_set_parent_worldstays,
    component_get_gameobject, object_get_name,
};
use crate::state::{
    SESSION, KIZUNA,
    LocatorPoint,
};

// ============================================
// IL2CPP Object Allocation Helpers (duplicated from kizuna_photo.rs — trivial wrappers)
// ============================================

/// Allocate an IL2CPP object from a class reference.
unsafe fn alloc_object(class: &Il2CppClass) -> *const u8 {
    let obj: &'static mut u8 = unity::il2cpp::instantiate_class(class)
        .expect("[PhotoMode+] Failed to allocate IL2CPP object");
    obj as *mut u8 as *const u8
}

/// Create a new empty GameObject with the given name.
unsafe fn create_game_object(name: &str) -> *const u8 {
    let go_class = Il2CppClass::from_name("UnityEngine", "GameObject")
        .expect("[PhotoMode+] Failed to find GameObject class");
    let go = alloc_object(go_class);
    let name_str: &Il2CppString = name.into();
    gameobject_ctor_with_name(go, name_str, None);
    go
}

/// Get a Transform from a GameObject.
unsafe fn get_transform(go: *const u8) -> *const u8 {
    gameobject_get_transform(go, None)
}

// ============================================
// Locator GameObject Creation
// ============================================

/// Create the spot root GO and locator child GOs.
/// Returns the root GO pointer. Locators are named "LocatorUnit_1", "LocatorUnit_2"
/// as children of the root — SetUp finds them by name via Ut.FindChildGameObject.
///
/// All locators spawn at the player character's position.
/// The player GO may be disabled (Hide was called), but HubPlayerController's
/// transform still holds the correct position.
pub(crate) unsafe fn create_locator_game_objects() -> *const u8 {
    // Create root GameObject
    let root = create_game_object("KizunaPhotoSpot");
    let root_transform = get_transform(root);

    // Use player position captured before Hide() (see hub_sequence_persistent_hook)
    let player_pos = KIZUNA.player_pos;

    transform_set_position(root_transform, player_pos, None);

    // Create all 4 locators at the player position
    for i in 0..4 {
        let name = format!("LocatorUnit{}", i + 1);
        let loc = create_game_object(&name);
        let loc_transform = get_transform(loc);
        transform_set_parent_worldstays(loc_transform, root_transform, false, None);
        transform_set_position(loc_transform, player_pos, None);
        println!("[PhotoMode+]   Locator{} at ({:.1}, {:.1}, {:.1})", i + 1, player_pos.x, player_pos.y, player_pos.z);
    }

    println!("[PhotoMode+] Created 4 locator GOs under root {:p} at player pos", root);

    root
}

// ============================================
// Locator Discovery
// ============================================

/// Discover locators from HubGroup in the current scene.
/// Called once during kizuna photo init after resources load.
/// Finds all children of HubGroup whose names start with "Locator"
/// and caches their world positions + rotations for quick teleporting.
///
/// HubGroup is typically INACTIVE at runtime (deactivated by HubLocatorGroup after InitAfterLoadScene).
/// GameObject.Find only finds active objects, so we read the pointer directly from:
///   HubSequence → m_HubLocatorGroup (offset 0xC8) → ActiveGroupRoot (offset 0x10)
pub unsafe fn discover_locators() {
    use crate::math::normalize_angle;

    KIZUNA.locators.clear();
    KIZUNA.locator_index = 0;

    // Read HubGroup from HubSequence → m_HubLocatorGroup → ActiveGroupRoot
    // This works even when the GO is inactive (bypasses GameObject.Find limitation)
    let hub_group = if !KIZUNA.hub_sequence.is_null() {
        let locator_group = *(KIZUNA.hub_sequence.add(0xC8) as *const *const u8);
        if !locator_group.is_null() {
            *(locator_group.add(0x10) as *const *const u8)
        } else {
            println!("[PhotoMode+] m_HubLocatorGroup is null");
            std::ptr::null()
        }
    } else {
        // Fallback: try GameObject.Find (only works if HubGroup is active)
        let hub_group_name: &Il2CppString = "HubGroup".into();
        gameobject_find(hub_group_name, None)
    };

    if hub_group.is_null() {
        println!("[PhotoMode+] HubGroup not found — no locators to discover");
        return;
    }

    let hub_transform = gameobject_get_transform(hub_group, None);
    if hub_transform.is_null() {
        println!("[PhotoMode+] HubGroup has no transform");
        return;
    }

    let child_count = transform_get_child_count(hub_transform, None);
    println!("[PhotoMode+] HubGroup has {} children, scanning for locators...", child_count);

    for i in 0..child_count {
        let child_transform = transform_get_child(hub_transform, i, None);
        if child_transform.is_null() { continue; }

        // Get the child's GameObject to read its name
        let child_go = component_get_gameobject(child_transform as *const u8, None);
        if child_go.is_null() { continue; }

        let name = object_get_name(child_go, None);
        let name_str = match name {
            Some(n) => n.to_string(),
            None => continue,
        };

        // Only include objects whose name starts with "Locator"
        if !name_str.starts_with("Locator") {
            continue;
        }

        // Read world position and rotation
        let pos = transform_get_position(child_transform, None);
        let euler = transform_get_euler(child_transform, None);

        // Simple hash for logging (sum of name bytes)
        let name_hash = name_str.bytes().fold(0u32, |acc, b| acc.wrapping_add(b as u32));

        KIZUNA.locators.push(LocatorPoint {
            position: crate::types::Vector3 {
                x: pos.x,
                y: pos.y + 1.5, // Offset camera above ground level (locators are at feet)
                z: pos.z,
            },
            euler_y: normalize_angle(euler.y),
            name_hash,
        });
    }

    // Sort by name_hash for deterministic ordering (roughly by locator number)
    KIZUNA.locators.sort_by_key(|l| l.name_hash);

    println!("[PhotoMode+] Discovered {} locators for hopping", KIZUNA.locators.len());
    for (i, loc) in KIZUNA.locators.iter().enumerate() {
        println!("[PhotoMode+]   [{:2}] pos=({:.1}, {:.1}, {:.1}) yaw={:.0}",
            i, loc.position.x, loc.position.y, loc.position.z, loc.euler_y);
    }
}

// ============================================
// Locator Hopping
// ============================================

/// Teleport camera AND photo spot to a locator by index.
/// Moves the spot root (and all parented characters) to the new position,
/// then sets camera position and applies.
pub unsafe fn hop_to_locator(index: usize) {
    if KIZUNA.locators.is_empty() {
        println!("[PhotoMode+] No locators available");
        return;
    }

    let idx = index % KIZUNA.locators.len();
    KIZUNA.locator_index = idx;
    let loc = &KIZUNA.locators[idx];

    // Move the photo spot root (and all children: locators, characters, effects)
    if !KIZUNA.spot_root.is_null() {
        let root_transform = get_transform(KIZUNA.spot_root);
        if !root_transform.is_null() {
            // Position spot root at the locator (ground level, no Y offset)
            let ground_pos = crate::types::Vector3 {
                x: loc.position.x,
                y: loc.position.y - 1.5, // Remove the camera Y offset to get ground level
                z: loc.position.z,
            };
            transform_set_position(root_transform, ground_pos, None);

            // Also reposition the child locator GOs relative to the new root
            let child_count = transform_get_child_count(root_transform, None);
            for i in 0..child_count {
                let child = transform_get_child(root_transform, i, None);
                if child.is_null() { continue; }
                if i == 0 {
                    // LocatorUnit1: at root position
                    transform_set_position(child, ground_pos, None);
                } else if i == 1 {
                    // LocatorUnit2: offset 2 units to the right based on locator yaw
                    let yaw_rad = loc.euler_y * std::f32::consts::PI / 180.0;
                    let pos2 = crate::types::Vector3 {
                        x: ground_pos.x + yaw_rad.cos() * 2.0,
                        y: ground_pos.y,
                        z: ground_pos.z - yaw_rad.sin() * 2.0,
                    };
                    transform_set_position(child, pos2, None);
                }
            }
            println!("[PhotoMode+] Moved photo spot to locator position");
        }
    }

    // Use the preview camera angle (behind+above, looking down) instead of ground-level teleport
    let yaw_rad = loc.euler_y * std::f32::consts::PI / 180.0;
    let dist = 8.0;
    let height = 5.0;
    SESSION.cam.position = crate::types::Vector3 {
        x: loc.position.x - yaw_rad.sin() * dist,
        y: loc.position.y + height,
        z: loc.position.z - yaw_rad.cos() * dist,
    };
    SESSION.cam.euler.x = 30.0; // look down
    SESSION.cam.euler.y = loc.euler_y;
    SESSION.cam.euler.z = 0.0; // no roll
    SESSION.cam.fov = 60.0; // reset FOV

    crate::camera::apply_free_cam();
    println!("[PhotoMode+] Hopped to locator [{}/{}] pos=({:.1}, {:.1}, {:.1}) yaw={:.0}",
        idx + 1, KIZUNA.locators.len(),
        loc.position.x, loc.position.y, loc.position.z, loc.euler_y);
}

