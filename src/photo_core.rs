//! Unified photo mode core — shared brain for both Somniel and Kizuna paths.
//!
//! Both entry points (PhotographModeSequence hook and HubSequence.Persistent hook)
//! set `PHOTO_PATH` and delegate to the shared types and dispatchers here.
//! The ~5% that differs is handled by `match PHOTO_PATH` branches.

use engage::menu::{BasicMenuItem, BasicMenuItemAttribute, BasicMenuItemMethods, BasicMenuResult};
use engage::mess::Mess;
use engage::proc::ProcInst;
use unity::prelude::*;
use unity::prelude::OptionalMethod;
use crate::buttons::Button;

// ============================================
// PhotoPath — which entry point is active
// ============================================

/// Which photo mode entry point is currently active.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PhotoPath {
    /// Somniel vanilla PhotographModeSequence hook path.
    /// Menu parent = PhotographSequence.
    Somniel,
    /// Kizuna hub walk-around path (HubSequence.Persistent hook).
    /// Menu parent = KizunaSuspendProc (bound to HubSequence).
    Kizuna,
}

impl Default for PhotoPath {
    fn default() -> Self {
        PhotoPath::Somniel
    }
}

// ============================================
// Module-local state
// ============================================

/// Somniel child proc tracking — saves the m_Child pointer after binding a keyboard/dialog.
/// Cleared after dispatch or when exiting photo mode.
pub(crate) static mut SOMNIEL_BOUND_CHILD: *const u8 = std::ptr::null();

/// Reset module-local state (called by reset_all_photo_state).
pub(crate) unsafe fn reset_photo_core_state() {
    SOMNIEL_BOUND_CHILD = std::ptr::null();
}

// ============================================
// Button dispatchers — unified input reading
// ============================================

impl Button {
    /// Check if the button is currently held, dispatching on path.
    /// Both paths now read pad directly (suspend proc blocks hub input).
    pub fn path_held(self, pad: &engage::pad::Pad, _path: PhotoPath) -> bool {
        self.held(pad)
    }

    /// Check if the button was pressed this frame, dispatching on path.
    pub fn path_pressed(self, pad: &engage::pad::Pad, _path: PhotoPath) -> bool {
        self.pressed(pad)
    }
}

// ============================================
// Menu parent dispatcher
// ============================================

/// Get the ProcInst parent for binding menus, based on current path.
/// Somniel: PhotographSequence. Kizuna: HubSequence.
pub unsafe fn get_menu_parent() -> Option<&'static ProcInst> {
    let path = crate::state::PHOTO_PATH;
    match path {
        PhotoPath::Somniel => {
            crate::state::SESSION.photograph_sequence
                .map(|seq| &*(seq as *const _ as *const ProcInst))
        }
        PhotoPath::Kizuna => {
            let hub = crate::state::KIZUNA.hub_sequence;
            if hub.is_null() {
                None
            } else {
                Some(&*(hub as *const ProcInst))
            }
        }
    }
}

/// Get the raw parent pointer (for keyboard bindings, etc.).
pub unsafe fn get_menu_parent_ptr() -> *const u8 {
    let path = crate::state::PHOTO_PATH;
    match path {
        PhotoPath::Somniel => {
            crate::state::SESSION.photograph_sequence
                .map(|seq| seq as *const _ as *const u8)
                .unwrap_or(std::ptr::null())
        }
        PhotoPath::Kizuna => crate::state::KIZUNA.suspend_proc,
    }
}

/// Update key help / titlebar to reflect fast mode toggle.
unsafe fn update_fast_mode_help(path: PhotoPath) {
    match path {
        PhotoPath::Somniel => {
            // FreeCam and CharacterControl both show key help bar
            crate::show_keyhelp(crate::types::MenuMode::None);
        }
        PhotoPath::Kizuna => {
            // Update via transition_kizuna_ui which picks the right KHID/titlebar
            crate::kizuna_mode::transition_kizuna_ui();
        }
    }
}

// ============================================
// Unified PhotoCommandItem (shared by Somniel + Kizuna)
// ============================================

/// Command menu item names for each path. Returns (name_mid, count).
unsafe fn command_name_mid(path: PhotoPath, index: i32) -> &'static Il2CppString {
    match path {
        PhotoPath::Somniel => match index {
            0 => Mess::get("MID_PFC_MENU_LOAD"),
            1 => Mess::get("MID_PFC_MENU_SAVE"),
            _ => "???".into(),
        },
        PhotoPath::Kizuna => match index {
            0 => Mess::get("MID_PFC_CMD_SAVE_SCENE"),
            1 => Mess::get("MID_PFC_CMD_LOAD_SCENE"),
            2 => Mess::get("MID_PFC_CMD_SAVE_SPOT"),
            3 => Mess::get("MID_PFC_CMD_LOAD_SPOT"),
            4 => Mess::get("MID_PFC_CMD_JUMP_SPOT"),
            5 => if crate::state::KIZUNA.map_player_visible {
                Mess::get("MID_PFC_CMD_HIDE_PLAYER")
            } else {
                Mess::get("MID_PFC_CMD_SHOW_PLAYER")
            },
            6 => if crate::state::KIZUNA.map_npcs_visible {
                Mess::get("MID_PFC_CMD_HIDE_MAP")
            } else {
                Mess::get("MID_PFC_CMD_SHOW_MAP")
            },
            7 => Mess::get("MID_PFC_CMD_MOVE_ALL"),
            8 => Mess::get("MID_PFC_CMD_EXIT"),
            _ => "???".into(),
        },
    }
}

/// Number of command items per path.
pub(crate) fn command_item_count() -> usize {
    unsafe {
        match crate::state::PHOTO_PATH {
            PhotoPath::Somniel => 2,
            PhotoPath::Kizuna => 9,
        }
    }
}

pub(crate) struct PhotoCommandItem;
impl BasicMenuItemMethods for PhotoCommandItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        unsafe { command_name_mid(crate::state::PHOTO_PATH, this.index) }
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuItemAttribute {
        unsafe {
            let path = crate::state::PHOTO_PATH;
            let item_index = if this.index < 0 {
                *(&this.index as *const i32).offset(1)
            } else {
                this.index
            };
            match path {
                PhotoPath::Somniel => BasicMenuItemAttribute::Enable,
                PhotoPath::Kizuna => crate::kizuna_mode::kizuna_command_build_attr(item_index),
            }
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::se_miss();
        }
        unsafe {
            match crate::state::PHOTO_PATH {
                PhotoPath::Somniel => crate::somniel_command_action(this.index),
                PhotoPath::Kizuna => crate::kizuna_mode::kizuna_command_action(this.index),
            }
        }
    }
}

pub(crate) fn patch_command_vtable(item: &mut BasicMenuItem) {
    let path = unsafe { crate::state::PHOTO_PATH };
    let b_call_fn: extern "C" fn(&mut BasicMenuItem, OptionalMethod) -> BasicMenuResult = match path {
        PhotoPath::Somniel => crate::custom_b_call,
        PhotoPath::Kizuna => crate::kizuna_mode::kizuna_b_call,
    };
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = b_call_fn as *mut u8);
}

/// Unified command menu open function — works for both Somniel and Kizuna paths.
/// `kizuna_return_to`: for Kizuna path, where to return when closing. Ignored for Somniel.
pub(crate) unsafe fn open_command_menu_with_return(kizuna_return_to: crate::kizuna_state::KizunaReturnTarget) {
    let path = crate::state::PHOTO_PATH;

    // Guards
    match path {
        PhotoPath::Somniel => {}
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() {
                println!("[PhotoMode+] Kizuna menu already open, skipping");
                return;
            }
        }
    }

    let parent = match get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let count = command_item_count();
    let menu = match crate::build_menu_with_parent::<PhotoCommandItem>(
        count, patch_command_vtable, parent, "CommandMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);

    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            use crate::types::MenuMode;
            crate::state::SESSION.preset_menu = Some(menu);
            crate::state::PHOTO_STATE = PhotoState::Menu(MenuContext::new(MenuMode::PhotoCommand));
            crate::open_titlebar("MID_PFC_TITLE_PHOTO_CMD", "MID_PFC_HELP_SELECT");
            crate::show_keyhelp(MenuMode::PhotoCommand);
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::kizuna_mode::set_kizuna_command_menu(menu);
            crate::state::KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::new(
                KizunaMenuMode::Command,
                kizuna_return_to,
            ));
            crate::kizuna_mode::transition_kizuna_ui();
            println!("[PhotoMode+] Command menu opened");
        }
    }
}

/// Convenience wrapper: open command menu with default return target (FreeCam).
pub(crate) unsafe fn open_command_menu() {
    open_command_menu_with_return(crate::kizuna_state::KizunaReturnTarget::FreeCam);
}

// ============================================
// Shared tick dispatchers — FreeCam & CharacterControl
// ============================================
// Both hooks (somniel PhotographCameraController.Update and kizuna HubSequence.Persistent)
// call these shared functions. Path-specific concerns (pad suppress, m_is_photograph_mode
// guard, m_Child lifecycle) stay in the hooks.

/// Shared FreeCam tick — handles help visibility, button checks, camera update.
///
/// Somniel hook must guard with `m_is_photograph_mode` before calling this.
/// Kizuna hook must save KIZUNA.hub_sequence before calling this.
pub(crate) unsafe fn tick_free_cam(pad: &engage::pad::Pad) {
    let path = crate::state::PHOTO_PATH;

    // --- Path-specific pre-work ---
    match path {
        PhotoPath::Somniel => {
            // Sync help visibility from vanilla PMS (X button toggles m_IsHelpVisible)
            let help_visible = crate::state::SESSION.photograph_mode_sequence
                .map(|pms| *((pms as *const _ as *const u8).add(0x88) as *const bool))
                .unwrap_or(true);
            // Hide game's hardcoded camera key help (we show our own KHID)
            let amc = crate::get_all_menu_content();
            if !amc.is_null() {
                crate::bindings::photograph_set_camera_key_help_visible(amc, false, None);
            }
            crate::bindings::key_help_set_visible(help_visible, None);
        }
        PhotoPath::Kizuna => {
            // Create PhotographTopSequence singleton on first ready frame
            if crate::state::KIZUNA.photo_ready && !crate::kizuna_mode::kizuna_singleton_created() {
                crate::kizuna_photo::create_photograph_top_sequence_singleton();
                crate::kizuna_mode::set_kizuna_singleton_created(true);
            }
            // X: toggle help visibility
            if Button::X.pressed(pad) {
                crate::state::KIZUNA.help_visible = !crate::state::KIZUNA.help_visible;
                crate::bindings::key_help_set_visible(crate::state::KIZUNA.help_visible, None);
            }
        }
    }

    // Shared + path-specific button handling (returns early if menu opened)
    tick_free_cam_buttons(pad, path);

    // Kizuna: always update look-at IK targets (even on frames a menu just opened)
    if path == PhotoPath::Kizuna {
        crate::look_at::tick_kizuna_look_at();
    }
}

/// Inner button handler for FreeCam — checks menu-open buttons and drives camera.
/// Separated so that kizuna post-tick (look-at IK) always runs regardless of early returns.
unsafe fn tick_free_cam_buttons(pad: &engage::pad::Pad, path: PhotoPath) {
    // Y: toggle fast mode
    if Button::Y.pressed(pad) {
        crate::state::SESSION.fast_mode = !crate::state::SESSION.fast_mode;
        update_fast_mode_help(path);
    }

    // OPEN_PHOTO_CMD: command menu
    if crate::buttons::OPEN_PHOTO_CMD.pressed(pad) {
        if path == PhotoPath::Somniel { crate::state::SESSION.capture_countdown = 0; }
        open_command_menu();
        return;
    }

    // Kizuna mid-tick: poll async init, check Plus (vanilla menus)
    if path == PhotoPath::Kizuna {
        crate::kizuna_photo::tick_kizuna_photo_init();
        if Button::PLUS.pressed(pad) && crate::state::KIZUNA.photo_ready {
            crate::kizuna_mode::open_vanilla_menus();
        }
    }

    // OPEN_CAMERA_CTRL: camera control menu
    if crate::buttons::OPEN_CAMERA_CTRL.pressed(pad) {
        if path == PhotoPath::Somniel { crate::state::SESSION.capture_countdown = 0; }
        crate::camera_control::open_camera_menu();
        return;
    }

    // ENTER_CHAR_CONTROL: character control mode
    if crate::buttons::ENTER_CHAR_CONTROL.pressed(pad) {
        if path == PhotoPath::Somniel { crate::state::SESSION.capture_countdown = 0; }
        match path {
            PhotoPath::Somniel => crate::char_control::enter_character_control(),
            PhotoPath::Kizuna => crate::kizuna_mode::enter_kizuna_char_control(),
        }
        return;
    }

    // L3: light control menu
    if Button::L3.pressed(pad) {
        crate::light_control::open_light_menu();
        return;
    }

    // Drive free camera + re-apply light values (game overwrites light rotation)
    crate::camera::update_free_cam(pad);
    crate::light_control::apply_light_values();
}

/// Shared CharacterControl tick — handles exit, submenus, movement, slot cycling.
///
/// Kizuna hook must save KIZUNA.hub_sequence before calling this.
pub(crate) unsafe fn tick_char_control(pad: &engage::pad::Pad) {
    let path = crate::state::PHOTO_PATH;

    // Keep camera stable while controlling character
    crate::camera::apply_free_cam();

    // Exit check (cancel / toggle-off)
    let exit_cancel = crate::buttons::EXIT_CHAR_CONTROL_CANCEL.pressed(pad);
    let exit_toggle = crate::buttons::EXIT_CHAR_CONTROL_TOGGLE.pressed(pad);
    if exit_cancel || exit_toggle {
        crate::char_control::hide_all_slot_highlights();
        match path {
            PhotoPath::Somniel => {
                crate::close_menus_and_titlebar();
                let button = if exit_cancel {
                    crate::buttons::EXIT_CHAR_CONTROL_CANCEL
                } else {
                    crate::buttons::EXIT_CHAR_CONTROL_TOGGLE
                };
                crate::state::PHOTO_STATE = crate::state_machine::PhotoState::Transition(
                    crate::state_machine::TransitionContext::to_free_cam(button.to_mask()),
                );
            }
            PhotoPath::Kizuna => {
                crate::state::KIZUNA_STATE = crate::state::KizunaState::FreeCam;
                crate::kizuna_mode::transition_kizuna_ui();
            }
        }
        return;
    }

    // Y: toggle fast mode
    if Button::Y.pressed(pad) {
        crate::state::SESSION.fast_mode = !crate::state::SESSION.fast_mode;
        update_fast_mode_help(path);
    }

    // Submenu buttons
    if crate::buttons::OPEN_PRECISION_MENU.pressed(pad) {
        crate::char_control::open_char_control_menu();
        return;
    }
    if crate::buttons::OPEN_TELEPORT.pressed(pad) {
        crate::char_control::open_teleport_menu();
        return;
    }
    if crate::buttons::OPEN_EXPRESSION.pressed(pad) {
        crate::char_control::open_expression_menu();
        return;
    }

    // Quick-toggle grounding (L3)
    if crate::buttons::TOGGLE_GROUNDING.pressed(pad) {
        crate::char_control::toggle_grounding_standalone();
    }

    // Cycle look-at target (ZR forward, ZL backward)
    if crate::buttons::LOOK_AT_NEXT.pressed(pad) {
        crate::look_at::step_look_at_target(true);
    }
    if crate::buttons::LOOK_AT_PREV.pressed(pad) {
        crate::look_at::step_look_at_target(false);
    }

    // Character movement with sticks
    crate::char_control::handle_character_control_input(pad);

    // L/R slot cycling (path-specific cycle function)
    if crate::buttons::PREV_SLOT.pressed(pad) {
        match path {
            PhotoPath::Somniel => crate::char_control::cycle_character_slot_somniel(false),
            PhotoPath::Kizuna => crate::kizuna_mode::cycle_char_slot_kizuna(false),
        }
    }
    if crate::buttons::NEXT_SLOT.pressed(pad) {
        match path {
            PhotoPath::Somniel => crate::char_control::cycle_character_slot_somniel(true),
            PhotoPath::Kizuna => crate::kizuna_mode::cycle_char_slot_kizuna(true),
        }
    }

    // Kizuna: update look-at IK targets
    if path == PhotoPath::Kizuna {
        crate::look_at::tick_kizuna_look_at();
    }
}

// ============================================
// Shared tick: Menu/Keyboard/Dialog active
// ============================================
// Both hooks delegate here when a menu, keyboard, dialog, or async operation is active.
// m_Child lifecycle detection works for both paths (ProcInst base class field at 0x38).

/// Kizuna edge-detection flag for m_Child null transition.
/// BasicMenu's ProcDescs complete immediately (the menu lives on via Unity MonoBehaviour),
/// so m_Child stays null while the menu is alive. Without this flag, the child-died handler
/// would fire every frame. We only dispatch on the null→non-null edge.
static mut KIZUNA_PREV_CHILD_WAS_NULL: bool = true;

/// Check whether the current state is still a "menu active" state for the given path.
unsafe fn is_menu_state_active(path: PhotoPath) -> bool {
    match path {
        PhotoPath::Somniel => matches!(crate::state::PHOTO_STATE,
            crate::state_machine::PhotoState::Menu(_) |
            crate::state_machine::PhotoState::Keyboard(_) |
            crate::state_machine::PhotoState::Dialog(_) |
            crate::state_machine::PhotoState::Restoring(_)),
        PhotoPath::Kizuna => crate::state::is_kizuna_menu_active(),
    }
}

/// Save the current m_Child of the somniel parent as the tracked child pointer.
/// Call after binding a keyboard, dialog, or restoring proc in somniel.
pub(crate) unsafe fn track_somniel_child() {
    if crate::state::PHOTO_PATH != PhotoPath::Somniel { return; }
    let parent = get_menu_parent_ptr();
    if parent.is_null() { return; }
    let child = *(parent.add(0x38) as *const *const u8);
    SOMNIEL_BOUND_CHILD = child;
    println!("[PhotoMode+] Tracking somniel child proc: {:?}", child);
}

/// Shared tick for when any menu, keyboard, dialog, or async operation is active.
///
/// Both hooks must set their parent pointer (PHOTOGRAPH_SEQUENCE / KIZUNA.hub_sequence)
/// before calling this. Both hooks must also ensure real buttons are in pad (kizuna
/// restores them; somniel doesn't suppress them).
pub(crate) unsafe fn tick_menu_active(pad: &engage::pad::Pad) {
    let path = crate::state::PHOTO_PATH;

    // 1. Child proc lifecycle detection.
    //
    // SOMNIEL: PhotographSequence has PMS as a permanent child, so m_Child is NEVER null.
    // Instead, we track the specific child we bound (SOMNIEL_BOUND_CHILD) and detect when
    // m_Child changes away from it (meaning our proc died and PMS is now the head child).
    // For Menu state: skip child detection entirely (menus close via b_call).
    //
    // KIZUNA: KIZUNA.suspend_proc has no permanent children, so m_Child becomes null
    // when our proc dies. Use edge detection for Menu state, always-check for others.
    let parent_ptr = get_menu_parent_ptr();
    if !parent_ptr.is_null() {
        let child = *(parent_ptr.add(0x38) as *const *const u8);

        let should_dispatch = match path {
            PhotoPath::Somniel => {
                let is_menu = matches!(crate::state::PHOTO_STATE,
                    crate::state_machine::PhotoState::Menu(_));
                if is_menu {
                    // Menus close via b_call; no child-based detection needed
                    false
                } else {
                    // Keyboard/Dialog/Restoring: check if tracked child was replaced
                    let tracked = SOMNIEL_BOUND_CHILD;
                    !tracked.is_null() && child != tracked
                }
            }
            PhotoPath::Kizuna => {
                let child_null = child.is_null();
                let is_menu = matches!(crate::state::KIZUNA_STATE,
                    crate::state::KizunaState::Menu(_));
                if is_menu {
                    let dispatch = child_null && !KIZUNA_PREV_CHILD_WAS_NULL;
                    KIZUNA_PREV_CHILD_WAS_NULL = child_null;
                    dispatch
                } else {
                    KIZUNA_PREV_CHILD_WAS_NULL = child_null;
                    child_null
                }
            }
        };

        if should_dispatch {
            match path {
                PhotoPath::Somniel => {
                    SOMNIEL_BOUND_CHILD = std::ptr::null();
                    crate::handle_somniel_child_died();
                }
                PhotoPath::Kizuna => crate::kizuna_mode::handle_kizuna_child_died(),
            }
            // If handler changed state out of menu, stop here
            if !is_menu_state_active(path) {
                return;
            }
        }
    }

    // 2. Kizuna: poll async photo init even during menus
    if path == PhotoPath::Kizuna {
        crate::kizuna_photo::tick_kizuna_photo_init();
    }

    // 3. Somniel-only: X/Y in LoadPreset menu (delete/rename)
    if path == PhotoPath::Somniel {
        if let crate::state_machine::PhotoState::Menu(ctx) = &crate::state::PHOTO_STATE {
            if ctx.mode == crate::types::MenuMode::LoadPreset {
                if Button::X.pressed(pad) {
                    let scene_index = ctx.highlighted_slot;
                    let scenes = crate::scenes::get_zone_scenes();
                    if scene_index < scenes.len() {
                        crate::dialogs::open_delete_confirmation_dialog(scene_index);
                        track_somniel_child();
                        return;
                    }
                }
                if Button::Y.pressed(pad) {
                    let scene_index = ctx.highlighted_slot;
                    let scenes = crate::scenes::get_zone_scenes();
                    if let Some(scene) = scenes.get(scene_index) {
                        let kb_ctx = crate::state_machine::KeyboardContext::for_rename(
                            scene_index, crate::state::GLOBAL_FRAME);
                        crate::state::PHOTO_STATE = crate::state_machine::PhotoState::Keyboard(kb_ctx);
                        crate::close_menus_and_titlebar();
                        let parent = get_menu_parent_ptr();
                        crate::bindings::software_keyboard_create_bind(
                            parent, crate::SCENE_NAME_MAX_LEN,
                            scene.name.as_str().into(),
                            engage::mess::Mess::get("MID_PFC_KB_RENAME"),
                            engage::mess::Mess::get("MID_PFC_KB_ENTER"),
                            0, std::ptr::null(), None,
                        );
                        track_somniel_child();
                        return;
                    }
                }
            }
        }
    }

    // 4. D-pad value stepping (suppressed when shift modifier held)
    if !crate::buttons::MENU_SHIFT_MODIFIER.held(pad) {
        if let Some(menu) = crate::state::SESSION.camera_menu {
            crate::camera_control::camera_dpad_step(menu);
        }
        if let Some(menu) = crate::state::SESSION.character_menu {
            crate::char_control::char_control_dpad_step(menu);
        }
        if let Some(menu) = crate::state::SESSION.light_menu {
            crate::light_control::light_dpad_step(menu);
        }
    }

    // 5. D-pad/stick menu position shifting
    match path {
        PhotoPath::Somniel => crate::handle_menu_dpad_position(),
        PhotoPath::Kizuna => crate::kizuna_mode::handle_kizuna_menu_dpad_position(pad),
    }

    // 6. Camera stability + look-at
    crate::camera::apply_free_cam();
    if path == PhotoPath::Kizuna {
        crate::look_at::tick_kizuna_look_at();
    }
}
