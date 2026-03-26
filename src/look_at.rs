//! Look-at IK system — per-character gaze target management.
//!
//! Controls whether characters look at the camera, a specific other character,
//! or have free gaze. Works with UpdateLook (LateUpdate delegate) which handles
//! the actual IK weight management and LookTarget positioning.

use crate::state::{
    SESSION, KIZUNA,
    KIZUNA_STATE, KizunaState, PHOTO_STATE,
};
use crate::state_machine::PhotoState;
use crate::types::{LookAtTarget, Vector3};
use crate::photography::{PhotographDisposManager, PhotographDisposInfo, dispos_manager_get_dispos_info_list};
use crate::char_control::get_char_slot_count;
use crate::bindings::{
    camera_get_main, component_get_transform, component_get_gameobject,
    gameobject_get_transform, transform_get_position, transform_set_position,
    transform_get_child_count, transform_get_child,
    character_get_body_animator, animator_get_bone_transform, object_get_name,
};
use engage::mess::Mess;
use unity::prelude::*;

/// Per-frame look-at flag sync for kizuna mode.
///
/// UpdateLook is registered as a LateUpdate delegate on each character (via SetUpCharacter →
/// CallOnSetupDone). It runs every frame and handles LookTarget positioning + IK weight
/// management. It checks `m_is_look_at_camera` to decide whether to drive weights up or down.
///
/// In kizuna mode, vanilla PMS.Tick (which toggles the flag via ChangeIsLookAtCamera) is
/// no-oped, so `m_is_look_at_camera` stays false and characters never look at camera.
///
/// This function sets `m_is_look_at_camera` based on the per-character look-at target so
/// UpdateLook (via update_look_hook) handles the rest:
/// - Camera/CameraPlus: flag=true → UpdateLook positions at camera, drives weights up
/// - Free/Character: flag=true → UpdateLook drives weights up, hook overrides position/weights
pub(crate) fn tick_kizuna_look_at() {
    unsafe {
        if !KIZUNA.photo_ready || crate::state::KIZUNA.dispos_manager.is_null() { return; }
        let manager = crate::state::KIZUNA.dispos_manager as *const PhotographDisposManager;
        let Some(list) = dispos_manager_get_dispos_info_list(manager, None) else { return };
        let base = list.as_ptr() as *const *mut PhotographDisposInfo;

        for i in 0..list.len() {
            let info = *base.add(i);
            if info.is_null() { continue; }
            if (*info).m_character_cmp.is_null() { continue; }

            // Skip emblem characters (GodM=3, GodF=4) — they may lack IK and
            // manipulating their look-at can trigger CRT rendering crashes
            let char_type = (*info).m_character_type;
            if char_type == 3 || char_type == 4 { continue; }

            let target = if i < 8 { SESSION.slots[i].look_at.as_ref() } else { None };

            match target {
                Some(LookAtTarget::Free) => {
                    // Free mode: UpdateLook drives weights to 0 naturally when flag is false.
                    // update_look_hook also zeroes weights after original for safety.
                    (*info).m_is_look_at_camera = false;
                }
                _ => {
                    // Camera (default) and Character(n): set flag so UpdateLook drives
                    // weights up. For Character(n), update_look_hook redirects the
                    // LookTarget position to the target character's head after original.
                    (*info).m_is_look_at_camera = true;
                }
            }
        }
    }
}

/// Cycle the look-at target for the current character slot.
/// Callers are responsible for updating their own UI (titlebar, menu text, etc.).
pub(crate) fn cycle_look_at_target() {
    unsafe {
        let slot = SESSION.char_slot;
        if slot >= 8 { return; }
        let count = get_char_slot_count();

        let current = &SESSION.slots[slot].look_at;
        let next = match current {
            None | Some(LookAtTarget::Camera) => Some(LookAtTarget::CameraPlus),
            Some(LookAtTarget::CameraPlus) => Some(LookAtTarget::Free),
            Some(LookAtTarget::Free) => {
                // Find first character slot (skip self)
                let mut target = None;
                for i in 0..count {
                    if i != slot {
                        target = Some(LookAtTarget::Character(i));
                        break;
                    }
                }
                // If no other characters, wrap to Camera
                target.or(Some(LookAtTarget::Camera))
            }
            Some(LookAtTarget::Character(current_target)) => {
                // Find next character slot after current_target (skip self)
                let mut target = None;
                for i in (current_target + 1)..count {
                    if i != slot {
                        target = Some(LookAtTarget::Character(i));
                        break;
                    }
                }
                // If no more, wrap to Camera
                target.or(Some(LookAtTarget::Camera))
            }
        };

        SESSION.slots[slot].look_at = next;
        println!("[PhotoMode+] cycle_look_at: slot {} -> {:?}", slot, next);
    }
}

/// Step the look-at target forward or backward for the current character slot.
/// Order: Camera → CameraPlus → Free → Character(0) → Character(1) → ... (skip self) → wrap.
/// Used by d-pad left/right in the character control menu.
pub(crate) fn step_look_at_target(forward: bool) {
    unsafe {
        let slot = SESSION.char_slot;
        if slot >= 8 { return; }
        let count = get_char_slot_count();

        // Build the ordered list of all possible targets
        let mut targets: Vec<LookAtTarget> = vec![
            LookAtTarget::Camera,
            LookAtTarget::CameraPlus,
            LookAtTarget::Free,
        ];
        for i in 0..count {
            if i != slot {
                targets.push(LookAtTarget::Character(i));
            }
        }

        // Find current position in the list
        let current = &SESSION.slots[slot].look_at;
        let current_idx = match current {
            None | Some(LookAtTarget::Camera) => 0,
            Some(LookAtTarget::CameraPlus) => 1,
            Some(LookAtTarget::Free) => 2,
            Some(LookAtTarget::Character(n)) => {
                targets.iter().position(|t| matches!(t, LookAtTarget::Character(m) if m == n))
                    .unwrap_or(0)
            }
        };

        // Step forward or backward with wrapping
        let next_idx = if forward {
            (current_idx + 1) % targets.len()
        } else {
            if current_idx == 0 { targets.len() - 1 } else { current_idx - 1 }
        };

        let next = Some(targets[next_idx]);
        SESSION.slots[slot].look_at = next;
        println!("[PhotoMode+] step_look_at: slot {} -> {:?}", slot, SESSION.slots[slot].look_at);
    }
}

/// Format the current look-at target for display
pub(crate) fn format_look_at_target(slot: usize) -> String {
    unsafe {
        match SESSION.slots.get(slot).map(|s| &s.look_at) {
            Some(Some(LookAtTarget::CameraPlus)) => Mess::get("MID_PFC_LOOKAT_CAMERA_PLUS").to_string(),
            Some(Some(LookAtTarget::Free)) => Mess::get("MID_PFC_LOOKAT_FREE").to_string(),
            Some(Some(LookAtTarget::Character(n))) => format!("{} {}", Mess::get("MID_PFC_LOOKAT_CHAR"), n + 1),
            _ => Mess::get("MID_PFC_LOOKAT_CAMERA").to_string(),
        }
    }
}

// ============================================
// UpdateLook hook + helpers (moved from lib.rs)
// ============================================

/// Find which slot index a PhotographDisposInfo pointer belongs to
pub(crate) fn find_slot_index(this: *const PhotographDisposInfo) -> Option<usize> {
    unsafe {
        let manager = crate::get_active_dispos_manager()?;
        let list = dispos_manager_get_dispos_info_list(manager, None)?;
        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        for i in 0..list.len() {
            if *base.add(i) == this {
                return Some(i);
            }
        }
        None
    }
}


/// Set IK solver weight on a LookAtIK object
/// LookAtIK.solver is at offset 0x38, solver.IKPositionWeight is at offset 0x20
pub(crate) unsafe fn set_ik_solver_weight(look_at_ik: *const u8, weight: f32) {
    if look_at_ik.is_null() { return; }
    let solver = *(look_at_ik.add(0x38) as *const *const u8);
    if solver.is_null() { return; }
    *(solver.add(0x20) as *mut f32) = weight; // IKPositionWeight
}

/// Redirect the IK solver's target transform.
/// IKSolverLookAt.target is at offset 0x58.
/// Vanilla setup points mascot solver.target at Camera.main.transform instead of
/// m_LookTarget (like normal characters). Redirecting to m_LookTarget makes our
/// position overrides work for Character(n) look-at targets.
pub(crate) unsafe fn set_ik_solver_target(look_at_ik: *const u8, target_transform: *const u8) {
    if look_at_ik.is_null() { return; }
    let solver = *(look_at_ik.add(0x38) as *const *const u8);
    if solver.is_null() { return; }
    *(solver.add(0x58) as *mut *const u8) = target_transform; // target Transform
}

/// Set IKSolverLookAt headWeight + bodyWeight on a LookAtIK component.
/// Vanilla SetUpPause sets these for humans but skips mascots.
/// Offsets: bodyWeight=0x78, headWeight=0x7C on IKSolverLookAt.
pub(crate) unsafe fn set_ik_solver_head_body_weight(look_at_ik: *const u8, head: f32, body: f32) {
    if look_at_ik.is_null() { return; }
    let solver = *(look_at_ik.add(0x38) as *const *const u8);
    if solver.is_null() { return; }
    *(solver.add(0x78) as *mut f32) = body;  // bodyWeight
    *(solver.add(0x7C) as *mut f32) = head;  // headWeight
}

/// Override a DisposInfo's m_LookTarget position to the actual camera world position.
/// Used by CameraPlus to remove vanilla's Y-flattening.
unsafe fn override_look_target_to_camera(info: *const PhotographDisposInfo) {
    let camera = camera_get_main(None);
    if camera.is_null() { return; }
    let cam_transform = component_get_transform(camera, None);
    if cam_transform.is_null() { return; }
    let cam_pos = transform_get_position(cam_transform, None);
    let look_target = (*info).m_look_target;
    if look_target.is_null() { return; }
    let lt_transform = gameobject_get_transform(look_target, None);
    if !lt_transform.is_null() {
        transform_set_position(lt_transform, cam_pos, None);
    }
}

/// HumanBodyBones.Head enum value for Animator.GetBoneTransform
const HUMAN_BODY_BONES_HEAD: i32 = 10;

/// Approximate head height offset from locator position (fallback for non-humanoid).
const HEAD_HEIGHT_OFFSET: f32 = 1.5;

/// Cached head bone transforms per slot (found via hierarchy search).
pub(crate) static mut SLOT_HEAD_TRANSFORM: [*const u8; 8] = [std::ptr::null(); 8];

/// The bone name to search for when GetBoneTransform(Head) fails.
const HEAD_BONE_NAME: &str = "c_head_jnt";

/// Recursively search a Transform hierarchy for a child with the given name.
unsafe fn find_transform_by_name(transform: *const u8, target: &str, max_depth: usize) -> *const u8 {
    if transform.is_null() || max_depth == 0 { return std::ptr::null(); }
    let go = component_get_gameobject(transform, None);
    if !go.is_null() {
        if let Some(name) = object_get_name(go, None) {
            if name.to_string() == target {
                return transform;
            }
        }
    }
    let child_count = transform_get_child_count(transform, None);
    for i in 0..child_count {
        let child = transform_get_child(transform, i, None);
        let found = find_transform_by_name(child, target, max_depth - 1);
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null()
}

/// Get a character's head position by slot index.
/// Uses Animator.GetBoneTransform(Head) for accurate per-character head height.
/// Falls back to locator + 1.5 for mascots or characters without a humanoid Animator.
fn get_char_head_position(slot: usize) -> Option<Vector3> {
    unsafe {
        let manager = crate::get_active_dispos_manager()?;
        let list = dispos_manager_get_dispos_info_list(manager, None)?;
        if slot >= list.len() { return None; }
        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info = *base.add(slot);
        if info.is_null() { return None; }

        let character = (*info).m_character_cmp;

        // 1. Check cached head transform (only if character pointer hasn't changed)
        if slot < SLOT_HEAD_TRANSFORM.len() && !SLOT_HEAD_TRANSFORM[slot].is_null() {
            if slot < SESSION.slots.len() && SESSION.slots[slot].character_ptr == character {
                return Some(transform_get_position(SLOT_HEAD_TRANSFORM[slot], None));
            }
            // Character changed — invalidate stale cache
            SLOT_HEAD_TRANSFORM[slot] = std::ptr::null();
        }
        if !character.is_null() {
            // 2. Try Animator.GetBoneTransform(Head) — works for Humanoid rigs
            let animator = character_get_body_animator(character, None);
            if !animator.is_null() {
                let head_transform = animator_get_bone_transform(animator, HUMAN_BODY_BONES_HEAD, None);
                if !head_transform.is_null() {
                    if slot < SLOT_HEAD_TRANSFORM.len() {
                        SLOT_HEAD_TRANSFORM[slot] = head_transform;
                    }
                    return Some(transform_get_position(head_transform, None));
                }
            }

            // 3. Search hierarchy for c_head_jnt by name — works for Generic rigs
            let go = component_get_gameobject(character, None);
            if !go.is_null() {
                let root_transform = gameobject_get_transform(go, None);
                if !root_transform.is_null() {
                    let head = find_transform_by_name(root_transform, HEAD_BONE_NAME, 12);
                    if !head.is_null() {
                        if slot < SLOT_HEAD_TRANSFORM.len() {
                            SLOT_HEAD_TRANSFORM[slot] = head;
                        }
                        return Some(transform_get_position(head, None));
                    }
                }
            }
        }

        // 4. Fallback: locator position + height offset
        let locator = (*info).m_locator;
        if locator.is_null() { return None; }
        let transform = gameobject_get_transform(locator, None);
        if transform.is_null() { return None; }
        let pos = transform_get_position(transform, None);
        Some(Vector3 { x: pos.x, y: pos.y + HEAD_HEIGHT_OFFSET, z: pos.z })
    }
}

/// Hook PhotographDisposInfo.UpdateLook to override look-at behavior
/// per-character based on SESSION.slots[slot].look_at.
///
/// After calling original (vanilla look-at-camera), we override:
/// - Free: zero IK weights (character doesn't look at anything)
/// - Character(n): redirect m_LookTarget to target's head position
/// - Camera/None: vanilla behavior (no override)
#[skyline::hook(offset = 0x268D760)]
pub fn update_look_hook(this: *const PhotographDisposInfo, method_info: OptionalMethod) {
    // Null safety: bail if this is null (shouldn't happen, but prevents crash)
    if this.is_null() { return; }

    unsafe {
        // Skip emblem characters (GodM=3, GodF=4) — they may lack IK components
        // and manipulating their look-at can trigger CRT rendering crashes
        let char_type = (*this).m_character_type;
        if char_type == 3 || char_type == 4 {
            call_original!(this, method_info);
            return;
        }

        // Only apply overrides when in photo mode or kizuna free cam/char control/menus
        // Note: VanillaMenus included so expression overrides persist through pose changes
        let kizuna_active = !matches!(KIZUNA_STATE, KizunaState::Walking);
        let photo_active = !matches!(PHOTO_STATE, PhotoState::Inactive);

        if !photo_active && !kizuna_active {
            call_original!(this, method_info);
            return;
        }

        // Find which slot this DisposInfo belongs to
        let slot = match find_slot_index(this) {
            Some(s) => s,
            None => {
                call_original!(this, method_info);
                return;
            }
        };
        if slot >= 8 {
            call_original!(this, method_info);
            return;
        }

        // Drive m_is_look_at_camera BEFORE calling original so vanilla UpdateLook
        // reads the correct flag. This replaces the vanilla A-button toggle and
        // mirrors tick_kizuna_look_at() for both vanilla photo mode and kizuna mode.
        let this_mut = this as *mut PhotographDisposInfo;
        let target = &SESSION.slots[slot].look_at;
        match target {
            Some(LookAtTarget::Free) => {
                (*this_mut).m_is_look_at_camera = false;
            }
            _ => {
                // Camera (None), CameraPlus, Character(n) — all need IK active
                (*this_mut).m_is_look_at_camera = true;
            }
        }

        // Mascot solver target fix: vanilla setup points the mascot's IK solver
        // target at Camera.main.transform instead of m_LookTarget (unlike normal
        // characters). Redirect it to m_LookTarget so our position overrides work.
        if char_type == crate::char_control::CHAR_TYPE_MASCOT {
            let ik_body = (*this).m_look_at_ik_body;
            if !ik_body.is_null() {
                let look_target = (*this).m_look_target;
                if !look_target.is_null() {
                    let lt_transform = gameobject_get_transform(look_target, None);
                    if !lt_transform.is_null() {
                        set_ik_solver_target(ik_body, lt_transform as *const u8);
                    }
                }
            }
        }

        // For Character(n) targets: pre-position m_LookTarget BEFORE calling original.
        // Vanilla's UpdateLook calculates a forward-vs-target angle to decide the IK weight.
        // If we only override the position AFTER, vanilla computes the angle against the
        // camera position and may lerp m_LookAtRate to 0 (>80° cutoff). By setting the
        // target position first, vanilla's angle check uses the correct direction.
        let char_target_head = match &SESSION.slots[slot].look_at {
            Some(LookAtTarget::Character(target_slot)) => get_char_head_position(*target_slot),
            _ => None,
        };
        if let Some(head_pos) = char_target_head {
            let look_target = (*this).m_look_target;
            if !look_target.is_null() {
                let transform = gameobject_get_transform(look_target, None);
                if !transform.is_null() {
                    transform_set_position(transform, head_pos, None);
                }
            }
        }

        // Call original (vanilla UpdateLook — positions LookTarget, drives IK weights)
        call_original!(this, method_info);

        // Post-original overrides based on look-at target
        let target = match &SESSION.slots[slot].look_at {
            Some(t) => t,
            None => {
                // Camera (default) — vanilla already handled it correctly
                return;
            }
        };

        match target {
            LookAtTarget::Camera => {
                // Vanilla behavior — already handled by original (Y-flattened, 80° limit)
            }
            LookAtTarget::CameraPlus => {
                // No Y-flattening (allows vertical head tilt), keeps 80° angle limit.
                // Original already ran and flattened Y; override m_LookTarget
                // to the actual camera position so the IK solver gets full 3D direction.
                // Weight is NOT forced — the 80° cutoff from original still applies.
                override_look_target_to_camera(this);
            }
            LookAtTarget::Free => {
                // Disable all IK look-at
                set_ik_solver_weight((*this).m_look_at_ik_eye, 0.0);
                set_ik_solver_weight((*this).m_look_at_ik_body, 0.0);
            }
            LookAtTarget::Character(target_slot) => {
                // One-time diagnostic per slot
                static mut LOOK_AT_DIAG_SLOT: [bool; 8] = [false; 8];
                if slot < 8 && !LOOK_AT_DIAG_SLOT[slot] {
                    LOOK_AT_DIAG_SLOT[slot] = true;
                    let ik_body = (*this).m_look_at_ik_body;
                    let ik_eye = (*this).m_look_at_ik_eye;
                    println!("[PhotoMode+] look-at DIAG: slot {} -> char {}, type={}, head={:?}, ik_body={}, ik_eye={}",
                        slot, target_slot, char_type,
                        char_target_head.map(|v| format!("({:.1},{:.1},{:.1})", v.x, v.y, v.z)),
                        !ik_body.is_null(), !ik_eye.is_null());
                }
                // Re-set m_LookTarget position (vanilla may have overwritten it)
                if let Some(head_pos) = char_target_head {
                    let look_target = (*this).m_look_target;
                    if !look_target.is_null() {
                        let transform = gameobject_get_transform(look_target, None);
                        if !transform.is_null() {
                            transform_set_position(transform, head_pos, None);
                        }
                    }
                } else {
                    println!("[PhotoMode+] look-at: slot {} -> char {} but head_pos=None!", slot, target_slot);
                }
                // Force m_LookAtRate to 1.0 to bypass vanilla's lerp-to-zero decay
                (*this_mut).m_look_at_rate = 1.0;
                // Force IK solver weights directly
                set_ik_solver_weight((*this).m_look_at_ik_eye, 1.0);
                set_ik_solver_weight((*this).m_look_at_ik_body, 1.0);
                // Mascots need headWeight/bodyWeight set because vanilla SetUpPause
                // skips these for mascot characters.
                if char_type == crate::char_control::CHAR_TYPE_MASCOT {
                    set_ik_solver_head_body_weight((*this).m_look_at_ik_body, 0.8, 0.3);
                }
            }
        }

    }
}
