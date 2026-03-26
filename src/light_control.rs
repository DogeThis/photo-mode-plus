//! Light control menu logic — shows Pitch/Yaw for all scene directional lights.
//!
//! Tracks its own pitch/yaw values (avoids euler gimbal lock) and applies them
//! to the sun, shadow light, and MainLight transforms simultaneously.
//!
//! Also contains the unified LightControlItem menu struct (shared by both Somniel and Kizuna).

use unity::prelude::*;
use engage::mess::Mess;
use engage::menu::{BasicMenuItem, BasicMenuItemMethods, BasicMenuItemAttribute, BasicMenuResult};
use crate::state::SESSION;
use crate::types::{MenuMode, Vector3};
use crate::photo_core::PhotoPath;
use crate::bindings::{component_get_transform, transform_get_euler, transform_set_euler};

/// Tracked light state. `None` = not yet initialized from the scene.
static mut LIGHT_STATE: Option<LightState> = None;

struct LightState {
    pitch: f32,
    yaw: f32,
    roll: f32,
    original_pitch: f32,
    original_yaw: f32,
    original_roll: f32,
}

/// Menu item count (Pitch, Yaw, Time of Day, Reset)
pub const LIGHT_MENU_COUNT: usize = 4;

/// Identifies a light field for keyboard editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightField {
    Pitch,
    Yaw,
}

impl LightField {
    /// Localized field name for the keyboard header.
    fn label(self) -> String {
        match self {
            Self::Pitch => Mess::get("MID_PFC_CAM_PITCH").to_string(),
            Self::Yaw => Mess::get("MID_PFC_CAM_YAW").to_string(),
        }
    }

    /// Format the keyboard header: "Field Name (Range: min ~ max)"
    pub fn keyboard_header(self) -> &'static Il2CppString {
        let range = Mess::get("MID_PFC_KB_HINT_RANGE");
        format!("{} ({range}: -360 ~ 360)", self.label()).into()
    }
}

/// Convert a light menu index (0-1) to a LightField.
/// Index 2 (Reset) has no keyboard entry.
pub fn menu_index_to_field(index: i32) -> Option<LightField> {
    match index {
        0 => Some(LightField::Pitch),
        1 => Some(LightField::Yaw),
        _ => None,
    }
}

/// Cap keyboard input to [-360, 360].
fn cap_angle(v: f32) -> f32 {
    v.clamp(-360.0, 360.0)
}

/// Initialize tracked pitch/yaw from the scene's sun light.
/// Called once on first light menu open per photo mode session.
pub fn init_light_values() {
    unsafe {
        if LIGHT_STATE.is_some() { return; }

        // Log both lights for discovery
        let sun = crate::bindings::render_settings_get_sun(None);
        if !sun.is_null() {
            let transform = component_get_transform(sun, None);
            if !transform.is_null() {
                let euler = transform_get_euler(transform, None);
                println!("[PhotoMode+] Sun raw euler: x={:.2} y={:.2} z={:.2}", euler.x, euler.y, euler.z);
                LIGHT_STATE = Some(LightState {
                    pitch: euler.x,
                    yaw: euler.y,
                    roll: euler.z,
                    original_pitch: euler.x,
                    original_yaw: euler.y,
                    original_roll: euler.z,
                });
            }
        }

        let tag: &Il2CppString = "MainLight".into();
        let go = crate::bindings::gameobject_find_with_tag(tag, None);
        if !go.is_null() {
            let transform = crate::bindings::gameobject_get_transform(go, None);
            if !transform.is_null() {
                let euler = transform_get_euler(transform, None);
                println!("[PhotoMode+] MainLight raw euler: x={:.2} y={:.2} z={:.2}", euler.x, euler.y, euler.z);
            }
        } else {
            println!("[PhotoMode+] MainLight not found (no 'MainLight' tag)");
        }

        if LIGHT_STATE.is_none() {
            println!("[PhotoMode+] Light init fallback: sun was null");
            LIGHT_STATE = Some(LightState {
                pitch: 0.0, yaw: 0.0, roll: 0.0,
                original_pitch: 0.0, original_yaw: 0.0, original_roll: 0.0,
            });
        }
    }
}

/// Apply tracked pitch/yaw to all lights (sun + MainLight).
/// No-op if light values haven't been initialized from the scene yet.
pub fn apply_light_values() {
    unsafe {
        let state = match &LIGHT_STATE {
            Some(s) => s,
            None => return,
        };
        let euler = Vector3 { x: state.pitch, y: state.yaw, z: state.roll };

        // Sun (= CharaShadowLight in this game — same transform)
        let sun = crate::bindings::render_settings_get_sun(None);
        if !sun.is_null() {
            let transform = component_get_transform(sun, None);
            if !transform.is_null() {
                transform_set_euler(transform, euler, None);
            }
        }

        // MainLight (tagged "MainLight" — controls shadow casting)
        let tag: &Il2CppString = "MainLight".into();
        let go = crate::bindings::gameobject_find_with_tag(tag, None);
        if !go.is_null() {
            let transform = crate::bindings::gameobject_get_transform(go, None);
            if !transform.is_null() {
                transform_set_euler(transform, euler, None);
            }
        }
    }
}

/// Restore original light rotations and clear state. Called on photo mode exit.
pub fn restore_light_values() {
    unsafe {
        if let Some(state) = &LIGHT_STATE {
            let euler = Vector3 { x: state.original_pitch, y: state.original_yaw, z: state.original_roll };

            let sun = crate::bindings::render_settings_get_sun(None);
            if !sun.is_null() {
                let transform = component_get_transform(sun, None);
                if !transform.is_null() {
                    transform_set_euler(transform, euler, None);
                }
            }

            let tag: &Il2CppString = "MainLight".into();
            let go = crate::bindings::gameobject_find_with_tag(tag, None);
            if !go.is_null() {
                let transform = crate::bindings::gameobject_get_transform(go, None);
                if !transform.is_null() {
                    transform_set_euler(transform, euler, None);
                }
            }

            println!("[PhotoMode+] Restored original light rotation");
        }
        LIGHT_STATE = None;
    }
}

/// Clear tracked state without restoring (for re-entry).
pub fn reset_light_state() {
    unsafe { LIGHT_STATE = None; }
}

/// Get current light euler angles (pitch, yaw, roll) if initialized.
pub fn get_light_euler() -> Option<[f32; 3]> {
    unsafe {
        LIGHT_STATE.as_ref().map(|s| [s.pitch, s.yaw, s.roll])
    }
}

/// Set light euler angles from saved scene data and apply.
pub fn set_light_euler(euler: [f32; 3]) {
    init_light_values(); // ensure state exists
    unsafe {
        if let Some(ref mut state) = LIGHT_STATE {
            state.pitch = euler[0];
            state.yaw = euler[1];
            state.roll = euler[2];
        }
    }
    apply_light_values();
}

// ============================================
// Menu item formatting and stepping
// ============================================

/// Menu items: 0=Pitch, 1=Yaw, 2=Time of Day, 3=Reset
pub fn light_get_name(index: i32) -> &'static Il2CppString {
    unsafe {
        let state = LIGHT_STATE.as_ref();
        match index {
            0 => format!("{}: {:.1}", Mess::get("MID_PFC_CAM_PITCH"),
                state.map_or(0.0, |s| s.pitch)).into(),
            1 => format!("{}: {:.1}", Mess::get("MID_PFC_CAM_YAW"),
                state.map_or(0.0, |s| s.yaw)).into(),
            2 => {
                let is_available = crate::state::PHOTO_PATH == PhotoPath::Somniel
                    || crate::kizuna_mode::is_tod_allowed();
                if is_available {
                    format!("{}: {}", Mess::get("MID_PFC_MENU_TOD"),
                        crate::time_of_day::get_timezone_name(SESSION.timezone)).into()
                } else {
                    Mess::get("MID_PFC_MENU_TOD")
                }
            }
            3 => Mess::get("MID_PFC_RESET_FIELD"),
            _ => "???".into(),
        }
    }
}

/// Handle d-pad/stick stepping on light menu.
/// D-pad: 1° per press (precise). Analog stick: proportional (~150°/sec at full tilt).
/// Also re-applies light values every frame to enforce keyboard/reset changes
/// (the game overwrites light rotations each frame).
pub fn light_dpad_step(menu: &engage::menu::BasicMenu<BasicMenuItem>) {
    unsafe {
        let state = match &mut LIGHT_STATE {
            Some(s) => s,
            None => return,
        };
        let idx = menu.select_index as i32;
        let changed = match idx {
            0 | 1 => {
                let current = if idx == 0 { state.pitch } else { state.yaw };
                let result = crate::input::step_value_proportional(current, -9999.0, 9999.0, 1.0, 1.25);
                if result != current {
                    if idx == 0 {
                        state.pitch = result;
                    } else {
                        state.yaw = result;
                    }
                    true
                } else {
                    false
                }
            }
            2 => {
                // Time of Day: D-pad L/R cycles 0↔1↔2↔3
                let dpad = crate::input::dpad_lr_direction_pub();
                if dpad != 0 {
                    let cur = SESSION.timezone;
                    let next = if dpad > 0 { (cur + 1) % 4 } else { (cur + 3) % 4 };
                    crate::time_of_day::change_time_of_day(next);
                    // change_time_of_day resets + re-inits LIGHT_STATE, so rebuild all items
                    for item in menu.menu_item_list.iter() {
                        item.rebuild_text();
                    }
                    return; // light values already applied by change_time_of_day
                }
                false
            }
            _ => false,
        };
        // Always re-apply — game overwrites light rotation each frame
        apply_light_values();
        if changed {
            let item = &menu.menu_item_list[idx as usize];
            item.rebuild_text();
        }
    }
}

/// Apply a keyboard result to a light field. Returns true if a value was applied.
pub fn apply_light_keyboard_result(field: &LightField, result: &str) -> bool {
    if result.is_empty() { return false; }
    let value = match result.parse::<f32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    unsafe {
        let state = match &mut LIGHT_STATE {
            Some(s) => s,
            None => return false,
        };
        match field {
            LightField::Pitch => state.pitch = cap_angle(value),
            LightField::Yaw => state.yaw = cap_angle(value),
        }
        apply_light_values();
    }
    true
}

/// Open the software keyboard for a light field.
/// `parent` is the proc parent pointer. `field` identifies which light property to edit.
/// Returns the initial text that was shown.
pub fn open_light_keyboard(parent: *const u8, field: LightField) -> Option<&'static Il2CppString> {
    let current_value = unsafe {
        let state = LIGHT_STATE.as_ref()?;
        match field {
            LightField::Pitch => state.pitch,
            LightField::Yaw => state.yaw,
        }
    };
    if parent.is_null() { return None; }
    let initial_text: &'static Il2CppString = format!("{:.1}", current_value).into();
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

/// Get the current value for a light field by menu index.
pub fn light_current_value(index: i32) -> Option<f32> {
    unsafe {
        let state = LIGHT_STATE.as_ref()?;
        match index {
            0 => Some(state.pitch),
            1 => Some(state.yaw),
            _ => None,
        }
    }
}

/// Reset light to original values.
pub fn light_reset(menu: Option<&engage::menu::BasicMenu<BasicMenuItem>>) {
    unsafe {
        if let Some(state) = &mut LIGHT_STATE {
            state.pitch = state.original_pitch;
            state.yaw = state.original_yaw;
            apply_light_values();
        }
        if let Some(menu) = menu {
            for item in menu.menu_item_list.iter() {
                item.rebuild_text();
            }
        }
    }
}

// ============================================
// Unified LightControlItem (shared by Somniel + Kizuna)
// ============================================

pub(crate) struct LightControlItem;
impl BasicMenuItemMethods for LightControlItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        light_get_name(this.index)
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuItemAttribute {
        let item_index = if this.index < 0 {
            unsafe { *(&this.index as *const i32).offset(1) }
        } else {
            this.index
        };
        if item_index == 2 {
            // Time of Day: disable in kizuna when zone doesn't support it
            unsafe {
                if crate::state::PHOTO_PATH == PhotoPath::Kizuna && !crate::kizuna_mode::is_tod_allowed() {
                    return BasicMenuItemAttribute::Disable;
                }
            }
        }
        BasicMenuItemAttribute::Enable
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::se_miss();
        }
        unsafe {
            match this.index {
                3 => {
                    // Reset pitch/yaw — same for both paths
                    light_reset(crate::state::SESSION.light_menu);
                    return BasicMenuResult::se_cursor();
                }
                2 => {
                    // Time of Day — open submenu
                    let path = crate::state::PHOTO_PATH;
                    match path {
                        PhotoPath::Somniel => {
                            crate::open_time_of_day_menu_from_light();
                        }
                        PhotoPath::Kizuna => {
                            use crate::state_machine::ButtonMask;
                            use crate::kizuna_state::*;
                            crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::TimeOfDay),
                                waiting_for: ButtonMask::A,
                                return_to: KizunaReturnTarget::FreeCam,
                            });
                            return BasicMenuResult::new();
                        }
                    }
                    return BasicMenuResult::new();
                }
                0 | 1 => {
                    if let Some(field) = menu_index_to_field(this.index) {
                        let path = crate::state::PHOTO_PATH;
                        match path {
                            PhotoPath::Somniel => {
                                use crate::state_machine::{PhotoState, KeyboardContext};
                                let kb_ctx = KeyboardContext::for_light_field(field, crate::state::GLOBAL_FRAME);
                                crate::state::PHOTO_STATE = PhotoState::Keyboard(kb_ctx);
                                crate::close_menus_and_titlebar();
                                let parent = crate::photo_core::get_menu_parent_ptr();
                                open_light_keyboard(parent, field);
                                crate::photo_core::track_somniel_child();
                            }
                            PhotoPath::Kizuna => {
                                use crate::state_machine::ButtonMask;
                                use crate::kizuna_state::*;
                                crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                                    target: KizunaTransitionTarget::OpenLightKeyboard { field },
                                    waiting_for: ButtonMask::A,
                                    return_to: KizunaReturnTarget::FreeCam,
                                });
                                return BasicMenuResult::new();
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

pub(crate) fn patch_light_vtable(item: &mut BasicMenuItem) {
    unsafe {
        let path = crate::state::PHOTO_PATH;
        match path {
            PhotoPath::Somniel => {
                item.get_class_mut()
                    .get_virtual_method_mut("OnSelect")
                    .map(|method| method.method_ptr = crate::custom_on_select as *mut u8);
                item.get_class_mut()
                    .get_virtual_method_mut("BCall")
                    .map(|method| method.method_ptr = crate::custom_b_call as *mut u8);
            }
            PhotoPath::Kizuna => {
                item.get_class_mut()
                    .get_virtual_method_mut("BCall")
                    .map(|method| method.method_ptr = crate::kizuna_mode::kizuna_b_call as *mut u8);
            }
        }
        // XCall is the same for both paths
        item.get_class_mut()
            .get_virtual_method_mut("XCall")
            .map(|method| method.method_ptr = light_x_call as *mut u8);
    }
}

extern "C" fn light_x_call(_this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        light_reset(crate::state::SESSION.light_menu);
        BasicMenuResult::se_cursor()
    }
}

/// Unified light menu open function — works for both Somniel and Kizuna paths.
pub(crate) unsafe fn open_light_menu() {
    let path = crate::state::PHOTO_PATH;

    // Guard: don't re-open if already in light menu
    match path {
        PhotoPath::Somniel => {
            if matches!(crate::state::PHOTO_STATE, crate::state_machine::PhotoState::Menu(ref ctx) if ctx.mode == MenuMode::LightControl) {
                return;
            }
        }
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() {
                return;
            }
        }
    }

    // Close any existing light menu
    if let Some(menu) = crate::state::SESSION.light_menu.take() {
        menu.close_anime_all();
    }

    // Initialize light values on first open
    init_light_values();

    // Build the menu with the appropriate parent
    let parent = match crate::photo_core::get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let menu = match crate::build_menu_with_parent::<LightControlItem>(
        LIGHT_MENU_COUNT, patch_light_vtable, parent, "LightControlMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    crate::state::SESSION.light_menu = Some(menu);

    // Path-specific state + UI updates
    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            let ctx = MenuContext::new(MenuMode::LightControl);
            crate::state::PHOTO_STATE = PhotoState::Menu(ctx);
            crate::open_titlebar("MID_PFC_TITLE_LIGHT_CTRL", "MID_PFC_HELP_LIGHT");
            crate::show_keyhelp(MenuMode::LightControl);
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::state::KIZUNA_STATE = KizunaState::Menu(
                KizunaMenuContext::new(KizunaMenuMode::Light, KizunaReturnTarget::FreeCam)
            );
            // Kizuna UI update is handled by transition_kizuna_ui() in kizuna_mode
            crate::open_titlebar("MID_PFC_TITLE_LIGHT_CTRL", "MID_PFC_HELP_LIGHT");
            crate::show_keyhelp(MenuMode::LightControl);
        }
    }
    println!("[PhotoMode+] Light control menu opened (path={:?})", path);
}
