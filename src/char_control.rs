//! Shared character control menu logic — used by both normal photo mode and kizuna mode.
//!
//! Contains the item formatting, d-pad stepping, X-reset, grounding toggle, L/R slot cycling,
//! expression get_name/commit, and teleport get_name/execute that are identical between the two
//! modes. Also contains the unified CharacterControlItem, TeleportMenuItem, and ExpressionMenuItem.

use unity::prelude::*;
use engage::mess::Mess;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuResult};
use engage::unitpool::UnitPool;
use engage::gamedata::{GodData, PersonData, Gamedata};
use unity::prelude::OptionalMethod;
use unity::il2cpp::Il2CppType;
use crate::state::{
    SESSION,
    PHOTO_STATE,
};
use crate::photo_core::PhotoPath;
use crate::get_slot_character;
use crate::bindings::{
    component_get_transform, transform_get_position,
    grounder_fbbik_reset_position, character_get_ik_foot, character_ik_foot_set_active,
    character_get_move, behaviour_set_enabled, component_get_component_in_children,
    gameobject_set_active, gameobject_get_transform,
    transform_set_position, transform_get_euler, transform_set_euler,
    time_get_delta, character_get_face_animator, animator_play_state,
};
use crate::photography::{PhotographDisposInfo, dispos_manager_get_dispos_info_list};
use crate::types::Vector3;
use crate::input::get_left_stick;

// ============================================
// Module-local state
// ============================================

/// Saved expression state before expression menu opened (for revert on B-cancel).
pub(crate) static mut EXPRESSION_SNAPSHOT: Option<Option<usize>> = None;

/// Reset module-local state (called by reset_all_photo_state).
pub(crate) unsafe fn reset_char_control_state() {
    EXPRESSION_SNAPSHOT = None;
}

// ============================================
// Face Expression Constants
// ============================================

pub(crate) const FACE_ANIME_NAMES: [&str; 13] = [
    "Angry", "Die", "Normal", "Pain", "Relax", "Sad",
    "Serious", "Shy", "Smile", "StandBy", "Status", "Strike", "Surprise",
];

/// Mascot has no separate face rig — expressions are baked into body pose frames.
/// Expression menu is disabled for mascot slots.

/// Character type 5 = Mascot in PhotographDisposInfo.CharacterType
pub(crate) const CHAR_TYPE_MASCOT: i32 = 5;

/// Get the character type for the given slot (0=None, 1=UnitM, 2=UnitF, 3=GodM, 4=GodF, 5=Mascot)
pub(crate) fn get_slot_character_type(slot: usize) -> i32 {
    unsafe {
        let manager = match crate::get_active_dispos_manager() {
            Some(m) => m,
            None => return 0,
        };
        let list = match crate::photography::dispos_manager_get_dispos_info_list(manager, None) {
            Some(l) => l,
            None => return 0,
        };
        if slot >= list.len() { return 0; }
        let base = list.as_ptr() as *const *const crate::photography::PhotographDisposInfo;
        let info = *base.add(slot);
        if info.is_null() { return 0; }
        (*info).m_character_type
    }
}

/// Check if the given slot is a mascot character.
pub(crate) fn is_slot_mascot(slot: usize) -> bool {
    get_slot_character_type(slot) == CHAR_TYPE_MASCOT
}

/// Get the expression names and count for the current slot.
/// Mascots have no expression support (returns empty).
pub(crate) fn expression_names_for_slot(slot: usize) -> (&'static [&'static str], usize) {
    if is_slot_mascot(slot) {
        (&[], 0)
    } else {
        (&FACE_ANIME_NAMES, FACE_ANIME_NAMES.len())
    }
}

/// Get the face thumbnail sprite for the character in the given slot.
/// Handles regular units (UnitPool), gods/emblems (GodData), and mascots (PersonData).
pub fn get_slot_face_sprite(slot: usize) -> *const u8 {
    unsafe {
        let manager = match crate::get_active_dispos_manager() { Some(m) => m, None => return std::ptr::null() };
        let list = match crate::photography::dispos_manager_get_dispos_info_list(manager, None) { Some(l) => l, None => return std::ptr::null() };
        if slot >= list.len() { return std::ptr::null(); }
        let base = list.as_ptr() as *const *const crate::photography::PhotographDisposInfo;
        let info = *base.add(slot);
        if info.is_null() { return std::ptr::null(); }

        let char_id = (*info).m_current_character_id;
        if char_id.is_null() { return std::ptr::null(); }

        // 1. Try UnitPool (regular characters)
        if let Some(unit) = UnitPool::get_from_person_mut(&*char_id, false) {
            let unit_ptr = unit as *const _ as *const u8;
            let sprite = crate::bindings::face_thumbnail_get_unit(unit_ptr, None);
            if !sprite.is_null() { return sprite; }
        }

        // 2. Try GodData (emblems)
        if let Some(god) = GodData::get(&*char_id) {
            let god_ptr = god as *const _ as *const u8;
            let sprite = crate::bindings::face_thumbnail_get_god(god_ptr, None);
            if !sprite.is_null() { return sprite; }
        }

        // 3. Try PersonData (mascots and other non-UnitPool characters)
        if let Some(person) = PersonData::get(&*char_id) {
            let person_ptr = person as *const _ as *const u8;
            let sprite = crate::bindings::face_thumbnail_get_person(person_ptr, None);
            if !sprite.is_null() { return sprite; }
        }

        std::ptr::null()
    }
}

/// Format a character control menu item name by index.
/// Items: 0=MoveSpeed, 1=PosX, 2=PosY, 3=PosZ, 4=RotY, 5=Grounding, 6=LookAt
pub fn char_control_get_name(index: i32) -> &'static Il2CppString {
    unsafe {
        match index {
            0 => format!("{}: {}", Mess::get("MID_PFC_CHR_MOVE_SPEED"), crate::format_sensitivity(SESSION.char_move_speed)).into(),
            1 => format!("{} X: {:.4}", Mess::get("MID_PFC_CHR_POS"), SESSION.char_pos.x).into(),
            2 => format!("{} Y: {:.4}", Mess::get("MID_PFC_CHR_POS"), SESSION.char_pos.y).into(),
            3 => format!("{} Z: {:.4}", Mess::get("MID_PFC_CHR_POS"), SESSION.char_pos.z).into(),
            4 => format!("{}: {:.2}", Mess::get("MID_PFC_CHR_ROT"), SESSION.char_rot_y).into(),
            5 => {
                let slot = SESSION.char_slot;
                let is_on = if slot < SESSION.slots.len() { SESSION.slots[slot].foot_ik } else { true };
                let state_key = if is_on { "MID_PFC_ON" } else { "MID_PFC_OFF" };
                format!("{}: {}", Mess::get("MID_PFC_CHR_GROUND"), Mess::get(state_key)).into()
            }
            6 => {
                let target = crate::look_at::format_look_at_target(SESSION.char_slot);
                let label: &'static Il2CppString = format!("{}: {}", Mess::get("MID_PFC_CHR_LOOKAT"), target).into();
                label
            }
            _ => "???".into(),
        }
    }
}

/// Get the current value for a character control field (for keyboard initial text).
/// Returns None for non-value items (MoveSpeed, Grounding, LookAt).
pub fn char_control_current_value(index: i32) -> Option<f32> {
    unsafe {
        match index {
            1 => Some(SESSION.char_pos.x),
            2 => Some(SESSION.char_pos.y),
            3 => Some(SESSION.char_pos.z),
            4 => Some(SESSION.char_rot_y),
            _ => None,
        }
    }
}

/// Toggle foot IK for the current slot without requiring a menu item.
/// Returns the new grounding state (true = ON, false = OFF).
pub(crate) fn toggle_grounding_standalone() -> bool {
    unsafe {
        let slot = SESSION.char_slot;
        let old_state = if slot < SESSION.slots.len() { SESSION.slots[slot].foot_ik } else { true };
        let new_state = !old_state;
        println!("[PhotoMode+] toggle_grounding: slot={} {} -> {}", slot, old_state, new_state);
        set_slot_foot_ik(slot, new_state);
        // When re-enabling IK, sync SESSION.char_pos.y from the character's actual
        // transform so the position state doesn't desync with the IK solver
        if new_state {
            if let Some(character_cmp) = get_slot_character(slot) {
                let char_transform = component_get_transform(character_cmp, None);
                if !char_transform.is_null() {
                    let actual_pos = transform_get_position(char_transform, None);
                    SESSION.char_pos.y = actual_pos.y;
                }
            }
        }
        new_state
    }
}

/// Handle A-press on "Grounding" toggle (index 5).
pub fn char_control_toggle_grounding(item: &BasicMenuItem) -> BasicMenuResult {
    toggle_grounding_standalone();
    item.rebuild_text();
    BasicMenuResult::se_cursor()
}

/// Handle X-press: reset an individual field to its original value.
/// Returns se_cursor on success, se_miss if no originals saved.
pub fn char_control_x_reset(index: i32, item: &BasicMenuItem, _menu: Option<&BasicMenu<BasicMenuItem>>) -> BasicMenuResult {
    unsafe {
        let orig_pos = match SESSION.char_original_pos {
            Some(p) => p,
            None => return BasicMenuResult::se_miss(),
        };
        let orig_rot = match SESSION.char_original_rot_y {
            Some(r) => r,
            None => return BasicMenuResult::se_miss(),
        };

        match index {
            0 => {
                // Reset move speed to default
                SESSION.char_move_speed = 2.0;
                item.rebuild_text();
                return BasicMenuResult::se_cursor();
            }
            1 => SESSION.char_pos.x = orig_pos.x,
            2 => SESSION.char_pos.y = orig_pos.y,
            3 => SESSION.char_pos.z = orig_pos.z,
            4 => SESSION.char_rot_y = orig_rot,
            5 => {
                set_slot_foot_ik(SESSION.char_slot, true);
            }
            _ => return BasicMenuResult::new(),
        }
        item.rebuild_text();
        apply_char1_transform();
    }
    BasicMenuResult::se_cursor()
}

/// Handle d-pad left/right stepping on the character control menu.
/// Steps move speed (0.1), position (0.1 * sensitivity) and rotation (1.0 * sensitivity).
pub fn char_control_dpad_step(menu: &BasicMenu<BasicMenuItem>) {
    unsafe {
        let idx = menu.select_index as i32;

        let changed = match idx {
            0 => {
                // Move Speed: step through named presets
                let steps = crate::sensitivity_values();
                let result = crate::input::step_value_table_proportional(SESSION.char_move_speed, &steps, 0.35);
                if result != SESSION.char_move_speed {
                    SESSION.char_move_speed = result;
                    true
                } else {
                    false
                }
            }
            1..=3 => {
                let dpad_step = 0.1 * SESSION.sensitivity;
                let stick_speed = 0.0375 * SESSION.sensitivity;
                let current = match idx {
                    1 => SESSION.char_pos.x,
                    2 => SESSION.char_pos.y,
                    3 => SESSION.char_pos.z,
                    _ => 0.0,
                };
                let result = crate::input::step_value_proportional(current, -9999.0, 9999.0, dpad_step, stick_speed);
                if result != current {
                    match idx {
                        1 => SESSION.char_pos.x = result,
                        2 => SESSION.char_pos.y = result,
                        3 => SESSION.char_pos.z = result,
                        _ => {}
                    }
                    apply_char1_transform();
                    true
                } else {
                    false
                }
            }
            4 => {
                let result = crate::input::step_value_proportional(SESSION.char_rot_y, -9999.0, 9999.0, 1.0, 0.75);
                if result != SESSION.char_rot_y {
                    // Wrap to 0..360 range
                    SESSION.char_rot_y = ((result % 360.0) + 360.0) % 360.0;
                    apply_char1_transform();
                    true
                } else {
                    false
                }
            }
            6 => {
                // Look At: step through targets with d-pad
                let dir = crate::input::dpad_lr_direction_pub();
                if dir != 0 {
                    crate::look_at::step_look_at_target(dir > 0);
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if changed {
            let item = &menu.menu_item_list[idx as usize];
            item.rebuild_text();
        }
    }
}

// ============================================
// Expression Preview (used by expression menu OnSelect)
// ============================================

/// Save current expression state for the active slot into EXPRESSION_SNAPSHOT.
pub fn expression_snapshot_save() {
    unsafe {
        let slot = SESSION.char_slot;
        let current = if slot < crate::state::SESSION.slots.len() {
            crate::state::SESSION.slots[slot].expression_override
        } else {
            None
        };
        EXPRESSION_SNAPSHOT = Some(current);
    }
}

/// Preview an expression by menu index. 0 = Default (None), 1+ = expression.
/// Mascots have 5 expressions, humans have 13.
pub fn expression_preview(index: i32) {
    unsafe {
        let slot = SESSION.char_slot;
        if slot >= crate::state::SESSION.slots.len() { return; }
        let (_names, count) = expression_names_for_slot(slot);
        match index {
            0 => {
                crate::state::SESSION.slots[slot].expression_override = None;
                restore_default_expression(slot);
            }
            i if i >= 1 && (i as usize) <= count => {
                let expr_idx = (i - 1) as usize;
                crate::state::SESSION.slots[slot].expression_override = Some(expr_idx);
                apply_expression_override(slot);
            }
            _ => {}
        }
    }
}

/// Shared OnSelect handler for expression menus — previews expression on cursor move.
/// Used by both somniel and kizuna expression vtable patchers.
pub extern "C" fn expression_on_select(this: &mut BasicMenuItem, _method_info: OptionalMethod) {
    unsafe {
        crate::original_on_select(this, None);
        expression_preview(this.index);
    }
}

/// Revert expression to snapshot, apply it, and clear snapshot.
pub fn expression_revert() {
    unsafe {
        if let Some(saved) = EXPRESSION_SNAPSHOT.take() {
            let slot = SESSION.char_slot;
            if slot < crate::state::SESSION.slots.len() {
                crate::state::SESSION.slots[slot].expression_override = saved;
                if saved.is_some() {
                    apply_expression_override(slot);
                } else {
                    restore_default_expression(slot);
                }
            }
        }
    }
}

/// Handle L/R slot cycling and rebuild all menu item text.
/// Returns se_cursor on success, se_miss if no more slots.
pub fn char_control_cycle_slot(forward: bool, menu: Option<&BasicMenu<BasicMenuItem>>) -> BasicMenuResult {
    unsafe {
        if !cycle_character_slot(forward) {
            return BasicMenuResult::se_miss();
        }
        if let Some(menu) = menu {
            for item in menu.menu_item_list.iter() {
                item.rebuild_text();
            }
        }
        show_slot_highlight();
        println!("[PhotoMode+] Char control: switched to slot {}", SESSION.char_slot);
    }
    BasicMenuResult::se_cursor()
}

// ============================================
// Expression Menu — Shared get_name / commit
// ============================================

/// Format an expression menu item name by index.
/// 0 = Default, 1-13 = face expression. Shows "*" marker for committed expression.
/// Mascots show a single "No Expressions" item.
pub fn expression_get_name(index: i32) -> &'static Il2CppString {
    unsafe {
        let slot = SESSION.char_slot;
        if is_slot_mascot(slot) {
            return Mess::get("MID_PFC_EXPR_NONE");
        }
        let (names, count) = expression_names_for_slot(slot);
        // Use snapshot (committed value) for the * marker, not the live preview
        let committed = if let Some(snap) = EXPRESSION_SNAPSHOT {
            snap
        } else {
            SESSION.slots.get(slot).map(|s| s.expression_override).flatten()
        };
        match index {
            0 => {
                let marker = if committed.is_none() { " *" } else { "" };
                let label: &'static Il2CppString = format!("{}{}", Mess::get("MID_PFC_EXPR_DEFAULT"), marker).into();
                label
            }
            i if i >= 1 && (i as usize) <= count => {
                let expr_idx = (i - 1) as usize;
                let marker = if committed == Some(expr_idx) { " *" } else { "" };
                let label: &'static Il2CppString = format!("{}{}", names[expr_idx], marker).into();
                label
            }
            _ => "???".into(),
        }
    }
}

/// Commit an expression selection (A-press). Applies override, clears snapshot.
pub fn expression_commit(index: i32) {
    unsafe {
        let slot = SESSION.char_slot;
        let (names, count) = expression_names_for_slot(slot);
        match index {
            0 => {
                if slot < SESSION.slots.len() {
                    SESSION.slots[slot].expression_override = None;
                }
                restore_default_expression(slot);
                println!("[PhotoMode+] Slot {} expression: Default", slot);
            }
            i if i >= 1 && (i as usize) <= count => {
                let expr_idx = (i - 1) as usize;
                if slot < SESSION.slots.len() {
                    SESSION.slots[slot].expression_override = Some(expr_idx);
                }
                apply_expression_override(slot);
                println!("[PhotoMode+] Slot {} expression: {}", slot, names[expr_idx]);
            }
            _ => {}
        }
        // Clear snapshot — we're committing this expression
        EXPRESSION_SNAPSHOT = None;
    }
}

// ============================================
// Teleport Menu — Shared get_name / execute
// ============================================

/// Format a teleport menu item name by index.
/// 0 = "Teleport Slot N Here", 1 = "Teleport All"
pub fn teleport_get_name(index: i32) -> &'static Il2CppString {
    unsafe {
        match index {
            0 => {
                let slot_display = SESSION.char_slot + 1;
                let label: &'static Il2CppString = format!("{} {}", Mess::get("MID_PFC_TELE_SLOT"), slot_display).into();
                label
            }
            1 => Mess::get("MID_PFC_TELE_ALL"),
            _ => "???".into(),
        }
    }
}

/// Execute a teleport action (A-press). Teleports slot or all, shows highlight.
pub fn teleport_execute(index: i32) -> BasicMenuResult {
    unsafe {
        match index {
            0 => {
                teleport_slot_to_camera(SESSION.char_slot, 0.0);
                show_slot_highlight();
            }
            1 => {
                teleport_all_to_camera();
                show_slot_highlight();
            }
            _ => {}
        }
    }
    BasicMenuResult::se_cursor()
}

// ============================================
// Unified TeleportMenuItem (shared by Somniel + Kizuna)
// ============================================

pub(crate) struct TeleportMenuItem;
impl BasicMenuItemMethods for TeleportMenuItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        teleport_get_name(this.index)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        teleport_execute(this.index)
    }
}

extern "C" fn teleport_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        let path = crate::state::PHOTO_PATH;
        match path {
            PhotoPath::Somniel => {
                use crate::state_machine::{PhotoState, TransitionContext, ButtonMask};
                crate::state::SESSION.teleport_menu = None;
                let trans = TransitionContext::to_character_control(ButtonMask::B);
                crate::state::PHOTO_STATE = PhotoState::Transition(trans);
                BasicMenuResult::close_cancel()
            }
            PhotoPath::Kizuna => {
                use crate::state_machine::ButtonMask;
                use crate::kizuna_state::*;
                crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                    target: KizunaTransitionTarget::CharacterControl,
                    waiting_for: ButtonMask::B,
                    return_to: KizunaReturnTarget::CharacterControl,
                });
                BasicMenuResult::new()
            }
        }
    }
}

fn teleport_lr_cycle(forward: bool) -> BasicMenuResult {
    unsafe {
        cycle_character_slot(forward);
        crate::update_character_control_titlebar();
        show_slot_highlight();
        if let Some(menu) = crate::state::SESSION.teleport_menu {
            for item in menu.menu_item_list.iter() {
                item.rebuild_text();
            }
        }
        BasicMenuResult::se_cursor()
    }
}

extern "C" fn teleport_l_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    teleport_lr_cycle(false)
}

extern "C" fn teleport_r_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    teleport_lr_cycle(true)
}

pub(crate) fn patch_teleport_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = teleport_b_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("LCall")
        .map(|method| method.method_ptr = teleport_l_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("RCall")
        .map(|method| method.method_ptr = teleport_r_call as *mut u8);
}

/// Unified teleport menu open function — works for both Somniel and Kizuna paths.
pub(crate) unsafe fn open_teleport_menu() {
    let path = crate::state::PHOTO_PATH;

    // Guard
    match path {
        PhotoPath::Somniel => {}
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() { return; }
        }
    }

    let parent = match crate::photo_core::get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let menu = match crate::build_menu_with_parent::<TeleportMenuItem>(
        2, patch_teleport_vtable, parent, "TeleportMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    crate::state::SESSION.teleport_menu = Some(menu);

    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            use crate::types::MenuMode;
            let ctx = MenuContext::new(MenuMode::CharacterControl);
            crate::state::PHOTO_STATE = PhotoState::Menu(ctx);
            crate::SLOT_TITLEBAR = ("", "MID_PFC_HELP_CHR_CTRL");
            crate::open_titlebar_with_slot("", "MID_PFC_HELP_CHR_CTRL");
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::state::KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::char_control());
            crate::open_titlebar_with_slot("", "MID_PFC_HELP_CHR_CTRL");
            crate::show_keyhelp(crate::types::MenuMode::CharacterControl);
        }
    }
    println!("[PhotoMode+] Teleport menu opened (path={:?})", path);
}

// ============================================
// Keyboard Result — Shared character field application
// ============================================

/// Convert a char control menu index (1-4) to CharacterField.
pub fn menu_index_to_field(index: i32) -> Option<crate::types::CharacterField> {
    match index {
        1 => Some(crate::types::CharacterField::PositionX),
        2 => Some(crate::types::CharacterField::PositionY),
        3 => Some(crate::types::CharacterField::PositionZ),
        4 => Some(crate::types::CharacterField::RotationY),
        _ => None,
    }
}

/// Open the software keyboard for a character control field.
/// `parent` is the proc parent pointer. `field` identifies which character property to edit.
/// Returns the initial text that was shown.
pub fn open_char_keyboard(parent: *const u8, field: crate::types::CharacterField) -> Option<&'static Il2CppString> {
    use crate::types::CharacterField;
    let current_value = unsafe {
        match field {
            CharacterField::PositionX => Some(SESSION.char_pos.x),
            CharacterField::PositionY => Some(SESSION.char_pos.y),
            CharacterField::PositionZ => Some(SESSION.char_pos.z),
            CharacterField::RotationY => Some(SESSION.char_rot_y),
        }
    }?;
    if parent.is_null() { return None; }
    let initial_text: &'static Il2CppString = format!("{:.4}", current_value).into();
    let header = field.keyboard_header();
    unsafe {
        crate::bindings::software_keyboard_create_bind(
            parent, 20, initial_text,
            header, "".into(),
            0, std::ptr::null(), None,
        );
    }
    Some(initial_text)
}

/// Apply a keyboard result to a character field. Returns true if value was applied.
pub fn apply_char_keyboard_result(field: &crate::types::CharacterField, result: &str) -> bool {
    use crate::types::*;
    if result.is_empty() { return false; }
    let value = match result.parse::<f32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    unsafe {
        match field {
            CharacterField::PositionX => SESSION.char_pos.x = value.clamp(CHAR_POS_MIN, CHAR_POS_MAX),
            CharacterField::PositionY => SESSION.char_pos.y = value.clamp(CHAR_POS_MIN, CHAR_POS_MAX),
            CharacterField::PositionZ => SESSION.char_pos.z = value.clamp(CHAR_POS_MIN, CHAR_POS_MAX),
            CharacterField::RotationY => SESSION.char_rot_y = ((value % 360.0) + 360.0) % 360.0,
        }
        apply_char1_transform();
    }
    true
}

// ============================================
// Unified ExpressionMenuItem (shared by Somniel + Kizuna)
// ============================================

pub(crate) struct ExpressionMenuItem;
impl BasicMenuItemMethods for ExpressionMenuItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        expression_get_name(this.index)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            expression_commit(this.index);
            let path = crate::state::PHOTO_PATH;
            match path {
                PhotoPath::Somniel => {
                    use crate::state_machine::{PhotoState, TransitionContext, ButtonMask};
                    crate::state::SESSION.expression_menu = None;
                    let trans = TransitionContext::to_character_control(ButtonMask::A);
                    crate::state::PHOTO_STATE = PhotoState::Transition(trans);
                    BasicMenuResult::close_cancel()
                }
                PhotoPath::Kizuna => {
                    use crate::state_machine::ButtonMask;
                    use crate::kizuna_state::*;
                    crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                        target: KizunaTransitionTarget::CharacterControl,
                        waiting_for: ButtonMask::A,
                        return_to: KizunaReturnTarget::CharacterControl,
                    });
                    BasicMenuResult::new()
                }
            }
        }
    }
}

extern "C" fn expression_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        expression_revert();
        let path = crate::state::PHOTO_PATH;
        match path {
            PhotoPath::Somniel => {
                use crate::state_machine::{PhotoState, TransitionContext, ButtonMask};
                crate::state::SESSION.expression_menu = None;
                let trans = TransitionContext::to_character_control(ButtonMask::B);
                crate::state::PHOTO_STATE = PhotoState::Transition(trans);
                BasicMenuResult::close_cancel()
            }
            PhotoPath::Kizuna => {
                use crate::state_machine::ButtonMask;
                use crate::kizuna_state::*;
                crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                    target: KizunaTransitionTarget::CharacterControl,
                    waiting_for: ButtonMask::B,
                    return_to: KizunaReturnTarget::CharacterControl,
                });
                BasicMenuResult::new()
            }
        }
    }
}

fn expression_lr_cycle(forward: bool) -> BasicMenuResult {
    unsafe {
        expression_revert();
        cycle_character_slot(forward);
        crate::update_character_control_titlebar();
        show_slot_highlight();
        // Close current expression menu and reopen for new character
        if let Some(menu) = crate::state::SESSION.expression_menu.take() {
            menu.close_anime_all();
        }
        // Kizuna: reset state so open guard passes
        if crate::state::PHOTO_PATH == PhotoPath::Kizuna {
            crate::state::KIZUNA_STATE = crate::kizuna_state::KizunaState::CharacterControl;
        }
        open_expression_menu();
        BasicMenuResult::new()
    }
}

extern "C" fn expression_l_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    expression_lr_cycle(false)
}

extern "C" fn expression_r_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    expression_lr_cycle(true)
}

pub(crate) fn patch_expression_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = expression_b_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("OnSelect")
        .map(|method| method.method_ptr = expression_on_select as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("LCall")
        .map(|method| method.method_ptr = expression_l_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("RCall")
        .map(|method| method.method_ptr = expression_r_call as *mut u8);
}

/// Unified expression menu open function — works for both Somniel and Kizuna paths.
pub(crate) unsafe fn open_expression_menu() {
    let path = crate::state::PHOTO_PATH;

    // Guard
    match path {
        PhotoPath::Somniel => {}
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() { return; }
        }
    }

    expression_snapshot_save();

    let (_names, count) = expression_names_for_slot(SESSION.char_slot);
    let item_count = count + 1; // +1 for "Default"

    let parent = match crate::photo_core::get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let menu = match crate::build_menu_with_parent::<ExpressionMenuItem>(
        item_count, patch_expression_vtable, parent, "ExpressionMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    crate::state::SESSION.expression_menu = Some(menu);

    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            use crate::types::MenuMode;
            let ctx = MenuContext::new(MenuMode::CharacterControl);
            crate::state::PHOTO_STATE = PhotoState::Menu(ctx);
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::state::KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::char_control());
        }
    }
    crate::SLOT_TITLEBAR = ("MID_PFC_TITLE_EXPRESSION", "MID_PFC_HELP_EXPRESSION");
    crate::open_titlebar_with_slot("MID_PFC_TITLE_EXPRESSION", "MID_PFC_HELP_EXPRESSION");
    crate::show_keyhelp(crate::types::MenuMode::CharacterControl);
    println!("[PhotoMode+] Expression menu opened (path={:?}, slot={})", path, SESSION.char_slot);
}

// ============================================
// Unified CharacterControlItem (shared by Somniel + Kizuna)
// ============================================

pub(crate) struct CharacterControlItem;
impl BasicMenuItemMethods for CharacterControlItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        char_control_get_name(this.index)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            match this.index {
                0 => return BasicMenuResult::new(),  // Move Speed: use d-pad (no A action)
                5 => return char_control_toggle_grounding(this),
                6 => {
                    crate::look_at::cycle_look_at_target();
                    this.rebuild_text();
                    return BasicMenuResult::se_cursor();
                }
                1..=4 => {
                    if let Some(field) = menu_index_to_field(this.index) {
                        let path = crate::state::PHOTO_PATH;
                        match path {
                            PhotoPath::Somniel => {
                                let kb_ctx = crate::state_machine::KeyboardContext::for_character_field(
                                    field, crate::state::GLOBAL_FRAME,
                                );
                                crate::state::PHOTO_STATE = crate::state_machine::PhotoState::Keyboard(kb_ctx);
                                crate::close_menus_and_titlebar();
                                let parent = crate::photo_core::get_menu_parent_ptr();
                                open_char_keyboard(parent, field);
                                crate::photo_core::track_somniel_child();
                            }
                            PhotoPath::Kizuna => {
                                use crate::state_machine::ButtonMask;
                                use crate::kizuna_state::*;
                                crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                                    target: KizunaTransitionTarget::OpenCharKeyboard { field },
                                    waiting_for: ButtonMask::A,
                                    return_to: KizunaReturnTarget::CharacterControl,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        BasicMenuResult::new()
    }
}

extern "C" fn char_control_x_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        char_control_x_reset(this.index, this, crate::state::SESSION.character_menu)
    }
}

extern "C" fn char_control_y_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    BasicMenuResult::se_miss()
}

fn char_control_lr_cycle(forward: bool) -> BasicMenuResult {
    unsafe {
        let result = char_control_cycle_slot(forward, crate::state::SESSION.character_menu);
        crate::update_character_control_titlebar();
        result
    }
}

extern "C" fn char_control_l_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    char_control_lr_cycle(false)
}

extern "C" fn char_control_r_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    char_control_lr_cycle(true)
}

pub(crate) fn patch_char_control_vtable(item: &mut BasicMenuItem) {
    let path = unsafe { crate::state::PHOTO_PATH };
    // BCall: somniel uses custom_b_call (close_cancel), kizuna uses kizuna_b_call (deferred)
    let b_call_fn: extern "C" fn(&mut BasicMenuItem, OptionalMethod) -> BasicMenuResult = match path {
        PhotoPath::Somniel => crate::custom_b_call,
        PhotoPath::Kizuna => crate::kizuna_mode::kizuna_b_call,
    };
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = b_call_fn as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("XCall")
        .map(|method| method.method_ptr = char_control_x_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("YCall")
        .map(|method| method.method_ptr = char_control_y_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("LCall")
        .map(|method| method.method_ptr = char_control_l_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("RCall")
        .map(|method| method.method_ptr = char_control_r_call as *mut u8);
}

/// Unified character control menu open function — works for both Somniel and Kizuna paths.
pub(crate) unsafe fn open_char_control_menu() {
    let path = crate::state::PHOTO_PATH;

    // Guards
    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::PhotoState;
            use crate::types::MenuMode;
            if matches!(crate::state::PHOTO_STATE, PhotoState::Menu(ref ctx) if ctx.mode == MenuMode::CharacterControl) {
                return;
            }
        }
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() { return; }
            if !crate::state::KIZUNA.photo_ready || crate::state::KIZUNA.dispos_manager.is_null() {
                println!("[PhotoMode+] Cannot open char control: kizuna photo not ready");
                return;
            }
        }
    }

    if let Some(menu) = crate::state::SESSION.character_menu.take() {
        menu.close_anime_all();
    }

    // Read latest character state
    read_char1_state();

    let parent = match crate::photo_core::get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let menu = match crate::build_menu_with_parent::<CharacterControlItem>(
        7, patch_char_control_vtable, parent, "CharControlMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    crate::state::SESSION.character_menu = Some(menu);

    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            use crate::types::MenuMode;
            let ctx = MenuContext::new(MenuMode::CharacterControl);
            crate::state::PHOTO_STATE = PhotoState::Menu(ctx);
            crate::SLOT_TITLEBAR = ("", "MID_PFC_HELP_CHR_ADJ");
            crate::open_titlebar_with_slot("", "MID_PFC_HELP_CHR_ADJ");
            crate::show_keyhelp(MenuMode::CharacterControl);
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::state::KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::char_control());
            crate::kizuna_mode::transition_kizuna_ui();
            println!("[PhotoMode+] Kizuna character control menu opened (slot {})", SESSION.char_slot);
        }
    }
}

// ============================================
// Character Physical Operations (moved from lib.rs)
// ============================================

/// Find GrounderFBBIK on a character via GetComponentInChildren, with per-slot caching.
fn find_grounder_fbbik(slot: usize, character_cmp: *const u8) -> *const u8 {
    unsafe {
        // Check cache first
        if slot < SESSION.slots.len() && !SESSION.slots[slot].grounder_fbbik.is_null() {
            return SESSION.slots[slot].grounder_fbbik;
        }

        // Find GrounderFBBIK via GetComponentInChildren (works for both combat and kizuna characters)
        if let Ok(class) = Il2CppClass::from_name("RootMotion.FinalIK", "GrounderFBBIK") {
            let il2cpp_type = class.get_type();
            if let Ok(type_object) = Il2CppType::get_object(il2cpp_type) {
                let grounder = component_get_component_in_children(
                    character_cmp,
                    type_object as *const _ as *const u8,
                    true, // include inactive
                    None,
                );
                if !grounder.is_null() {
                    if slot < SESSION.slots.len() {
                        SESSION.slots[slot].grounder_fbbik = grounder;
                    }
                    return grounder;
                }
            }
        }

        std::ptr::null()
    }
}

/// Set foot IK (grounding) for a character slot.
///
/// SetupForTalk() disables ALL Grounder and FBBIK MonoBehaviours on talk characters.
/// To re-enable grounding, we must:
/// 1. Enable the GrounderFBBIK MonoBehaviour itself (so Update() runs)
/// 2. Enable FullBodyBipedIK (so the solver fires OnPreUpdate delegate)
/// 3. Set Grounder._initiated=false to force Initiate() re-run (re-subscribes OnSolverUpdate)
/// 4. Set Grounder.weight=1.0
/// 5. Call ResetPosition to clear stale IK offsets
pub fn set_slot_foot_ik(slot: usize, active: bool) {
    unsafe {
        let Some(character_cmp) = get_slot_character(slot) else { return };

        // 1. Find GrounderFBBIK (via CharacterIKFoot or GetComponentInChildren fallback)
        let grounder = find_grounder_fbbik(slot, character_cmp);
        if !grounder.is_null() {
            // Grounder.weight (offset 0x18) — controls grounding strength
            let old_weight = *(grounder.add(0x18) as *const f32);
            *(grounder.add(0x18) as *mut f32) = if active { 1.0 } else { 0.0 };

            // Enable/disable the GrounderFBBIK MonoBehaviour itself.
            // SetupForTalk disables this; without it enabled, Update() never runs.
            behaviour_set_enabled(grounder, active, None);

            // GrounderFBBIK.ik (offset 0x40) → FullBodyBipedIK
            let fbbik = *(grounder.add(0x40) as *const *const u8);
            if !fbbik.is_null() {
                behaviour_set_enabled(fbbik, active, None);
                // skipSolverUpdate (offset 0x32)
                *(fbbik.add(0x32) as *mut bool) = !active;
            }

            if active {
                // Force re-initialization: set Grounder._initiated (offset 0x38) to false.
                // This makes Update() call Initiate() on the next frame, which
                // re-subscribes OnSolverUpdate to the FBBIK solver's OnPreUpdate delegate.
                *(grounder.add(0x38) as *mut bool) = false;

                // Check Grounding.layers (LayerMask) — if 0, raycasts hit nothing
                let grounding = *(grounder.add(0x20) as *const *const u8);
                if !grounding.is_null() {
                    let layers = *(grounding.add(0x10) as *const i32);
                    if layers == 0 {
                        // Fallback: enable all layers so ground detection works
                        *(grounding.add(0x10) as *mut i32) = -1;
                        println!("[PhotoMode+] set_foot_ik: slot={} Grounding.layers was 0, set to ALL", slot);
                    }
                    // Only log on actual state change (avoids spam from SetUpPause auto-pose cycling)
                    if old_weight != 1.0 {
                        println!("[PhotoMode+] set_foot_ik: slot={} active=true weight={:.1}->1.0 grounder+fbbik enabled, _initiated reset, layers={}",
                            slot, old_weight, *(grounding.add(0x10) as *const i32));
                    }
                }
            } else if old_weight != 0.0 {
                // Only log on actual state change
                println!("[PhotoMode+] set_foot_ik: slot={} active=false weight={:.1}->0.0 grounder+fbbik disabled",
                    slot, old_weight);
            }

            // Reset stale pelvis/leg/spine IK offsets — but only if the solver
            // is already initialized. When we just set _initiated=false above,
            // the solver's sub-objects (pelvis, legs) may not exist yet;
            // ResetPosition() would null-deref on Pelvis.Reset().
            // Initiate() will handle the reset on the next Update() frame.
            let initiated = *(grounder.add(0x38) as *const bool);
            if initiated {
                // Double-check: solver._pelvis must be non-null
                let solver = *(grounder.add(0x20) as *const *const u8); // Grounder.solver (Grounding @ 0x20)
                let pelvis_ok = if !solver.is_null() {
                    let pelvis = *(solver.add(0x60) as *const *const u8); // Grounding._pelvis @ 0x60
                    !pelvis.is_null()
                } else {
                    false
                };
                if pelvis_ok {
                    grounder_fbbik_reset_position(grounder, None);
                }
            }
        } else {
            println!("[PhotoMode+] set_foot_ik: slot={} active={} NO grounder found", slot, active);
        }

        // Also toggle CharacterIKFoot.SetActive if it exists (combat characters)
        let ik_foot = character_get_ik_foot(character_cmp, None);
        if !ik_foot.is_null() {
            character_ik_foot_set_active(ik_foot, active, None);
        }

        // Toggle CharacterMove if it exists (null on kizuna/talk characters)
        let char_move = character_get_move(character_cmp, None);
        if !char_move.is_null() {
            behaviour_set_enabled(char_move, active, None);
        }

        if slot < SESSION.slots.len() {
            SESSION.slots[slot].foot_ik = active;
        }
    }
}

/// Update CharacterMove.m_PrevY to match the current Y position for a character slot.
/// This prevents CharacterMove.LateUpdate from lerping the character back to the old Y
/// when CharacterMove is re-enabled.
/// Uses Character.get_Move() getter to ensure lazy cache is resolved.
pub fn update_char_move_prev_y(slot: usize, y: f32) {
    unsafe {
        let Some(character_cmp) = get_slot_character(slot) else { return };

        let char_move = character_get_move(character_cmp, None);
        if char_move.is_null() { return; }

        // CharacterMove.m_PrevY at offset 0x48
        *(char_move.add(0x48) as *mut f32) = y;
    }
}

/// Read the transform of the currently selected character's locator
pub(crate) fn read_char1_locator() -> Option<*const u8> {
    unsafe {
        let manager = crate::get_active_dispos_manager()?;
        let list = dispos_manager_get_dispos_info_list(manager, None)?;
        if SESSION.char_slot >= list.len() { return None; }
        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info = *base.add(SESSION.char_slot);
        if info.is_null() { return None; }
        let locator = (*info).m_locator;
        if locator.is_null() { return None; }
        let transform = gameobject_get_transform(locator, None);
        if transform.is_null() { return None; }
        Some(transform)
    }
}

/// Get the total number of character slots
pub(crate) fn get_char_slot_count() -> usize {
    unsafe {
        let manager = match crate::get_active_dispos_manager() { Some(m) => m, None => return 0 };
        match dispos_manager_get_dispos_info_list(manager, None) {
            Some(list) => list.len(),
            None => 0,
        }
    }
}

/// Cycle to next/previous character slot and update state.
/// Core logic shared by Somniel and Kizuna modes.
/// Returns true if cycling succeeded (count > 0).
pub(crate) fn cycle_character_slot(forward: bool) -> bool {
    unsafe {
        let count = get_char_slot_count();
        if count == 0 { return false; }

        if forward {
            SESSION.char_slot = (SESSION.char_slot + 1) % count;
        } else {
            SESSION.char_slot = if SESSION.char_slot == 0 { count - 1 } else { SESSION.char_slot - 1 };
        }

        // Read new character's state and save originals for reset
        read_char1_state();
        SESSION.char_original_pos = Some(SESSION.char_pos);
        SESSION.char_original_rot_y = Some(SESSION.char_rot_y);
        true
    }
}

/// Cycle character slot in Somniel photo mode (updates titlebar).
pub(crate) fn cycle_character_slot_somniel(forward: bool) {
    if cycle_character_slot(forward) {
        crate::update_character_control_titlebar();
        show_slot_highlight();
    }
}

/// Show the selection highlight effect on the current SESSION.char_slot.
/// Hides all other slot effects first, then activates the current one.
/// Also positions the effect at the slot's locator (where the character stands).
pub(crate) fn show_slot_highlight() {
    unsafe {
        let manager = match crate::get_active_dispos_manager() { Some(m) => m, None => return };
        let manager_ptr = manager as *const u8;
        let effect_list_ptr = *(manager_ptr.add(0x38) as *const *const u8);
        if effect_list_ptr.is_null() { return; }
        let list_size = *(effect_list_ptr.add(0x18) as *const i32);
        let items_ptr = *(effect_list_ptr.add(0x10) as *const *const u8);
        // Hide all effects, then show the selected slot's effect at its character position
        for i in 0..list_size as usize {
            let effect_go = *(items_ptr.add(0x20 + i * 8) as *const *const u8);
            if !effect_go.is_null() {
                let is_active = i == SESSION.char_slot;
                gameobject_set_active(effect_go, is_active, None);
                if is_active {
                    // Position effect at the slot's locator transform
                    if let Some(locator_transform) = read_slot_locator(i) {
                        let pos = transform_get_position(locator_transform, None);
                        let effect_transform = gameobject_get_transform(effect_go, None);
                        if !effect_transform.is_null() {
                            transform_set_position(effect_transform, pos, None);
                        }
                    }
                }
            }
        }
    }
}

/// Update the highlight effect position to follow the current control slot.
/// Called each frame during CharacterControl after apply_char1_transform.
pub(crate) fn update_slot_highlight_position() {
    update_slot_highlight_position_for(unsafe { SESSION.char_slot });
}

/// Update the highlight effect position for a specific slot.
/// Used by scene restore to sync each slot's highlight individually.
pub(crate) fn update_slot_highlight_position_for(slot: usize) {
    unsafe {
        let manager = match crate::get_active_dispos_manager() { Some(m) => m, None => return };
        let manager_ptr = manager as *const u8;
        let effect_list_ptr = *(manager_ptr.add(0x38) as *const *const u8);
        if effect_list_ptr.is_null() { return; }
        let list_size = *(effect_list_ptr.add(0x18) as *const i32);
        if slot >= list_size as usize { return; }
        let items_ptr = *(effect_list_ptr.add(0x10) as *const *const u8);
        let effect_go = *(items_ptr.add(0x20 + slot * 8) as *const *const u8);
        if effect_go.is_null() { return; }
        let effect_transform = gameobject_get_transform(effect_go, None);
        if effect_transform.is_null() { return; }
        if let Some(locator_transform) = read_slot_locator(slot) {
            let pos = transform_get_position(locator_transform, None);
            transform_set_position(effect_transform, pos, None);
        }
    }
}

/// Read the locator transform for any slot index.
pub(crate) fn read_slot_locator(slot: usize) -> Option<*const u8> {
    unsafe {
        let manager = crate::get_active_dispos_manager()?;
        let list = dispos_manager_get_dispos_info_list(manager, None)?;
        if slot >= list.len() { return None; }
        let base = list.as_ptr() as *const *const PhotographDisposInfo;
        let info = *base.add(slot);
        if info.is_null() { return None; }
        let locator = (*info).m_locator;
        if locator.is_null() { return None; }
        let transform = gameobject_get_transform(locator, None);
        if transform.is_null() { return None; }
        Some(transform)
    }
}

/// Hide all slot highlight effects.
pub(crate) fn hide_all_slot_highlights() {
    unsafe {
        let manager = match crate::get_active_dispos_manager() { Some(m) => m, None => return };
        let manager_ptr = manager as *const u8;
        let effect_list_ptr = *(manager_ptr.add(0x38) as *const *const u8);
        if effect_list_ptr.is_null() { return; }
        let list_size = *(effect_list_ptr.add(0x18) as *const i32);
        let items_ptr = *(effect_list_ptr.add(0x10) as *const *const u8);
        for i in 0..list_size as usize {
            let effect_go = *(items_ptr.add(0x20 + i * 8) as *const *const u8);
            if !effect_go.is_null() {
                gameobject_set_active(effect_go, false, None);
            }
        }
    }
}

/// Read character 1's current position and rotation from the locator
pub(crate) fn read_char1_state() {
    unsafe {
        if let Some(transform) = read_char1_locator() {
            SESSION.char_pos = transform_get_position(transform, None);
            let euler = transform_get_euler(transform, None);
            SESSION.char_rot_y = euler.y;
        }
    }
}

/// Apply SESSION.char_pos and SESSION.char_rot_y to the locator transform.
/// Behavior depends on IK state:
/// - IK ON: raycast down from SESSION.char_pos to find ground, place locator at ground level.
///   GrounderFBBIK then fine-tunes feet/pelvis from there. Character follows as child.
/// - IK OFF: set both locator AND character transform + m_PrevY for exact floating position.
pub(crate) fn apply_char1_transform() {
    unsafe {
        if let Some(transform) = read_char1_locator() {
            let slot = SESSION.char_slot;
            let ik_on = slot < SESSION.slots.len() && SESSION.slots[slot].foot_ik;

            // Always set locator position + rotation
            transform_set_position(transform, SESSION.char_pos, None);
            let current_euler = transform_get_euler(transform, None);
            transform_set_euler(transform, Vector3 {
                x: current_euler.x,
                y: SESSION.char_rot_y,
                z: current_euler.z,
            }, None);

            if !ik_on {
                // IK OFF: also override character transform + m_PrevY for exact positioning
                if let Some(character_cmp) = get_slot_character(slot) {
                    let char_transform = component_get_transform(character_cmp, None);
                    if !char_transform.is_null() {
                        transform_set_position(char_transform, SESSION.char_pos, None);
                    }
                }
                update_char_move_prev_y(slot, SESSION.char_pos.y);
            }
            // IK ON: character follows locator as child; GrounderFBBIK handles feet autonomously
        }
    }
}


/// Enter character control mode from FreeCam
pub(crate) fn enter_character_control() {
    unsafe {
        SESSION.char_slot = 0;

        // Read current character state
        read_char1_state();

        // Save originals for reset
        SESSION.char_original_pos = Some(SESSION.char_pos);
        SESSION.char_original_rot_y = Some(SESSION.char_rot_y);

        PHOTO_STATE = crate::state_machine::PhotoState::CharacterControl;
        crate::SLOT_TITLEBAR = ("", "MID_PFC_HELP_CHR_CTRL");
        crate::update_character_control_titlebar();
        crate::show_keyhelp(crate::types::MenuMode::None);
        show_slot_highlight();
    }
}

/// Handle character control input (sticks, d-pad) - called each frame in CharacterControl state
pub(crate) fn handle_character_control_input(pad: &engage::pad::Pad) {
    unsafe {
        let dt = time_get_delta(None);
        let boost = if SESSION.fast_mode { 3.0 } else { 1.0 };
        let move_speed = SESSION.char_move_speed * boost;

        // Left stick - move in XZ plane relative to camera yaw
        let (lx, ly) = get_left_stick(pad);
        let yaw_rad = SESSION.cam.euler.y.to_radians();
        let fwd_x = yaw_rad.sin();
        let fwd_z = yaw_rad.cos();
        let right_x = (yaw_rad + std::f32::consts::FRAC_PI_2).sin();
        let right_z = (yaw_rad + std::f32::consts::FRAC_PI_2).cos();

        SESSION.char_pos.x += (fwd_x * ly + right_x * lx) * move_speed * dt;
        SESSION.char_pos.z += (fwd_z * ly + right_z * lx) * move_speed * dt;

        // Right stick horizontal + D-pad left/right - rotate character
        let (rx, _) = crate::input::get_right_stick(pad);
        let buttons = &pad.npad_state.buttons;
        let dpad_rx = if buttons.left() { -1.0f32 } else if buttons.right() { 1.0 } else { 0.0 };
        let rotation_input = if rx.abs() > dpad_rx.abs() { rx } else { dpad_rx };
        let rotation_speed = 180.0; // max degrees per second at full deflection
        SESSION.char_rot_y += rotation_input * rotation_speed * dt;
        while SESSION.char_rot_y < 0.0 { SESSION.char_rot_y += 360.0; }
        while SESSION.char_rot_y >= 360.0 { SESSION.char_rot_y -= 360.0; }

        // D-pad up/down - move Y
        if buttons.up() {
            SESSION.char_pos.y += move_speed * dt;
        }
        if buttons.down() {
            SESSION.char_pos.y -= move_speed * dt;
        }

        // Apply to transform and keep highlight ring in sync
        apply_char1_transform();
        update_slot_highlight_position();
    }
}

// ============================================
// Teleport Characters to Camera View
// ============================================

/// Set position and rotation on an arbitrary slot's locator + character transforms.
/// Like apply_char1_transform() but for any slot, not just SESSION.char_slot.
/// Set position and rotation for a character slot.
/// IK ON: set locator only, let GrounderFBBIK handle feet. IK OFF: set both + m_PrevY.
fn set_slot_position_and_rotation(slot: usize, pos: Vector3, rot_y: f32) {
    unsafe {
        let ik_on = slot < SESSION.slots.len() && SESSION.slots[slot].foot_ik;

        if let Some(locator_transform) = read_slot_locator(slot) {
            transform_set_position(locator_transform, pos, None);
            let current_euler = transform_get_euler(locator_transform, None);
            transform_set_euler(locator_transform, Vector3 {
                x: current_euler.x,
                y: rot_y,
                z: current_euler.z,
            }, None);
        }
        if !ik_on {
            // IK OFF: also override character transform + m_PrevY
            if let Some(character_cmp) = get_slot_character(slot) {
                let char_transform = component_get_transform(character_cmp, None);
                if !char_transform.is_null() {
                    transform_set_position(char_transform, pos, None);
                }
            }
            update_char_move_prev_y(slot, pos.y);
        }
        // IK ON: character follows locator as child
    }
}

/// Teleport a single slot to in front of the camera with optional horizontal offset.
pub(crate) fn teleport_slot_to_camera(slot: usize, offset_right: f32) {
    unsafe {
        let forward = crate::math::euler_to_forward(&SESSION.cam.euler);
        let right = crate::math::euler_to_right(&SESSION.cam.euler);
        let distance = 5.0;

        let target = Vector3 {
            x: SESSION.cam.position.x + forward.x * distance + right.x * offset_right,
            y: SESSION.cam.position.y + forward.y * distance,
            z: SESSION.cam.position.z + forward.z * distance + right.z * offset_right,
        };

        // Face toward camera
        let face_yaw = crate::math::normalize_angle(SESSION.cam.euler.y + 180.0);

        if slot == SESSION.char_slot {
            SESSION.char_pos = target;
            SESSION.char_rot_y = face_yaw;
            apply_char1_transform();
        } else {
            set_slot_position_and_rotation(slot, target, face_yaw);
        }
        println!("[PhotoMode+] Teleported slot {} to ({:.2},{:.2},{:.2})",
            slot, target.x, target.y, target.z);
    }
}

/// Teleport all occupied slots to in front of the camera, spaced in a line.
pub(crate) fn teleport_all_to_camera() {
    let count = get_char_slot_count();
    if count == 0 { return; }
    let spacing = 1.5;
    let half = (count as f32 - 1.0) / 2.0;
    for i in 0..count {
        let offset = (i as f32 - half) * spacing;
        teleport_slot_to_camera(i, offset);
    }
    println!("[PhotoMode+] Teleported all {} slots to camera view", count);
}

/// Apply expression override for a slot.
/// Uses Character.get_FaceAnimator + Animator.Play (face animator under c_head_jnt).
/// Mascots are not supported (no separate face rig).
pub(crate) fn apply_expression_override(slot: usize) {
    unsafe {
        if is_slot_mascot(slot) { return; }
        let (names, count) = expression_names_for_slot(slot);
        let expr_idx = match SESSION.slots.get(slot).map(|s| s.expression_override).flatten() {
            Some(idx) if idx < count => idx,
            _ => return,
        };
        let character_cmp = match get_slot_character(slot) {
            Some(c) => c,
            None => return,
        };
        let animator = character_get_face_animator(character_cmp, None);
        if animator.is_null() { return; }
        let name: &'static Il2CppString = names[expr_idx].into();
        animator_play_state(animator, name, 0, 0.0, None);
    }
}

/// Restore the default facial expression for a slot by reading m_face_anime
/// from the current PhotographPauseData. Falls back to "Normal" if unavailable.
/// Mascots are skipped (no separate face rig).
pub(crate) fn restore_default_expression(slot: usize) {
    unsafe {
        if is_slot_mascot(slot) { return; }
        let character_cmp = match get_slot_character(slot) {
            Some(c) => c,
            None => return,
        };
        let animator = character_get_face_animator(character_cmp, None);
        if animator.is_null() { return; }

        // Read the pose's own face expression from m_current_pause_data.m_face_anime
        let face_name: &'static Il2CppString = if let Some(manager) = crate::get_active_dispos_manager() {
            if let Some(list) = dispos_manager_get_dispos_info_list(manager, None) {
                if slot < list.len() {
                    let base = list.as_ptr() as *const *const PhotographDisposInfo;
                    let info = *base.add(slot);
                    if !info.is_null() {
                        let pause_data = (*info).m_current_pause_data;
                        if !pause_data.is_null() && !(*pause_data).m_face_anime.is_null() {
                            &*(*pause_data).m_face_anime
                        } else {
                            "Normal".into()
                        }
                    } else {
                        "Normal".into()
                    }
                } else {
                    "Normal".into()
                }
            } else {
                "Normal".into()
            }
        } else {
            "Normal".into()
        };
        animator_play_state(animator, face_name, 0, 0.0, None);
    }
}

// ============================================
// Expression Persistence — SetUpPause Hook
// ============================================

/// Hook PhotographDisposInfo.SetUpPause to re-apply expression and foot IK overrides.
/// SetUpPause explicitly calls Animator.Play(faceAnimator, pauseData.FaceAnime) which resets
/// our custom expression, and re-enables FBBIK/GrounderFBBIK which resets our foot IK toggle.
/// We call original first, then re-apply our overrides.
#[skyline::hook(offset = 0x268CE70)]
pub fn setup_pause_hook(this: *const PhotographDisposInfo, method_info: OptionalMethod) {
    call_original!(this, method_info);

    if this.is_null() { return; }

    unsafe {
        let slot = match crate::look_at::find_slot_index(this) {
            Some(s) => s,
            None => return,
        };
        if slot >= 8 { return; }

        // Re-apply expression override (humans only — mascots have no face rig)
        if !is_slot_mascot(slot) {
            if let Some(expr_idx) = SESSION.slots.get(slot).map(|s| s.expression_override).flatten() {
                let (names, count) = expression_names_for_slot(slot);
                if expr_idx < count {
                    let character = (*this).m_character_cmp;
                    if !character.is_null() {
                        let animator = character_get_face_animator(character, None);
                        if !animator.is_null() {
                            let name: &'static Il2CppString = names[expr_idx].into();
                            animator_play_state(animator, name, 0, 0.0, None);
                        }
                    }
                }
            }
        }

        // Re-apply foot IK state after SetUpPause.
        // Only do a full re-init (cache clear + _initiated reset) when the character
        // object changed (new character → SetupForTalk killed IK deeply).
        // For pose-only changes on the same character, just ensure weight/enabled
        // stay correct — avoids a 1-frame IK gap that causes a visible flash.
        if slot < SESSION.slots.len() {
            let character = (*this).m_character_cmp;
            let prev_character = if slot < SESSION.slots.len() {
                SESSION.slots[slot].character_ptr
            } else {
                std::ptr::null()
            };
            let character_changed = character.is_null()
                || prev_character.is_null()
                || character != prev_character;

            // Update tracked pointer
            if slot < SESSION.slots.len() {
                SESSION.slots[slot].character_ptr = character;
            }

            if character_changed {
                // New character: clear caches and do full re-init
                if slot < SESSION.slots.len() {
                    SESSION.slots[slot].grounder_fbbik = std::ptr::null();
                    crate::look_at::SLOT_HEAD_TRANSFORM[slot] = std::ptr::null();
                }
                set_slot_foot_ik(slot, SESSION.slots[slot].foot_ik);
            } else if SESSION.slots[slot].foot_ik {
                // Same character, IK should be on: just ensure weight and enabled
                // without resetting _initiated (avoids flash)
                let grounder = if slot < SESSION.slots.len() {
                    SESSION.slots[slot].grounder_fbbik
                } else {
                    std::ptr::null()
                };
                if !grounder.is_null() {
                    *(grounder.add(0x18) as *mut f32) = 1.0; // weight
                    behaviour_set_enabled(grounder, true, None);
                    let fbbik = *(grounder.add(0x40) as *const *const u8);
                    if !fbbik.is_null() {
                        behaviour_set_enabled(fbbik, true, None);
                        *(fbbik.add(0x32) as *mut bool) = false; // skipSolverUpdate
                    }
                }
            } else {
                // Same character, IK should be off
                set_slot_foot_ik(slot, false);
            }
        }
    }
}
