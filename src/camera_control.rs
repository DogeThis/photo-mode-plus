//! Shared camera control menu logic — used by both somniel photo mode and kizuna mode.
//!
//! Contains the item formatting, d-pad stepping, field value reading/application,
//! and the unified CameraControlItem struct that dispatches on PHOTO_PATH for the ~5%
//! that differs (keyboard flow, Take Photo, reset sources).

use unity::prelude::*;
use engage::mess::Mess;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuResult};
use unity::prelude::OptionalMethod;
use crate::state::SESSION;
use crate::camera::apply_free_cam;
use crate::types::FreeCamState;
use crate::photo_core::PhotoPath;
use crate::math::normalize_angle;

/// Identifies a camera field for keyboard editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraField {
    Sensitivity,
    PosX,
    PosY,
    PosZ,
    Pitch,
    Yaw,
    Roll,
    Fov,
}

/// Clamping limits shared by keyboard input and d-pad stepping.
const SENS_MIN: f32 = 0.1;
const SENS_MAX: f32 = 50.0;
const POS_MIN: f32 = -9999.0;
const POS_MAX: f32 = 9999.0;
const ANGLE_MIN: f32 = -180.0;
const ANGLE_MAX: f32 = 180.0;
const FOV_MIN: f32 = 5.0;
const FOV_MAX: f32 = 150.0;

impl CameraField {
    /// Valid range for this field.
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Sensitivity => (SENS_MIN, SENS_MAX),
            Self::PosX | Self::PosY | Self::PosZ => (POS_MIN, POS_MAX),
            Self::Pitch | Self::Yaw | Self::Roll => (ANGLE_MIN, ANGLE_MAX),
            Self::Fov => (FOV_MIN, FOV_MAX),
        }
    }

    /// Localized field name for the keyboard header.
    fn label(self) -> String {
        match self {
            Self::Sensitivity => Mess::get("MID_PFC_CAM_SENS").to_string(),
            Self::PosX => format!("{} X", Mess::get("MID_PFC_CAM_POS")),
            Self::PosY => format!("{} Y", Mess::get("MID_PFC_CAM_POS")),
            Self::PosZ => format!("{} Z", Mess::get("MID_PFC_CAM_POS")),
            Self::Pitch => Mess::get("MID_PFC_CAM_PITCH").to_string(),
            Self::Yaw => Mess::get("MID_PFC_CAM_YAW").to_string(),
            Self::Roll => Mess::get("MID_PFC_CAM_ROLL").to_string(),
            Self::Fov => Mess::get("MID_PFC_CAM_FOV").to_string(),
        }
    }

    /// Format the keyboard header: "Field Name (Range: min ~ max)"
    pub fn keyboard_header(self) -> &'static Il2CppString {
        let (min, max) = self.range();
        let range = Mess::get("MID_PFC_KB_HINT_RANGE");
        format!("{} ({range}: {min} ~ {max})", self.label()).into()
    }
}

/// Format a camera control menu item name by index.
/// Items: 0=Sensitivity, 1=Reset, 2=PosX, 3=PosY, 4=PosZ, 5=Pitch, 6=Yaw, 7=Roll, 8=FOV
pub fn camera_get_name(index: i32) -> &'static Il2CppString {
    unsafe {
        match index {
            0 => format!("{}: {}", Mess::get("MID_PFC_CAM_SENS"), crate::format_sensitivity(SESSION.sensitivity)).into(),
            1 => Mess::get("MID_PFC_CAM_RESET_X"),
            2 => format!("{} X: {:.4}", Mess::get("MID_PFC_CAM_POS"), SESSION.cam.position.x).into(),
            3 => format!("{} Y: {:.4}", Mess::get("MID_PFC_CAM_POS"), SESSION.cam.position.y).into(),
            4 => format!("{} Z: {:.4}", Mess::get("MID_PFC_CAM_POS"), SESSION.cam.position.z).into(),
            5 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_PITCH"), SESSION.cam.euler.x).into(),
            6 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_YAW"), SESSION.cam.euler.y).into(),
            7 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_ROLL"), SESSION.cam.euler.z).into(),
            8 => format!("{}: {:.2}", Mess::get("MID_PFC_CAM_FOV"), SESSION.cam.fov).into(),
            _ => "???".into(),
        }
    }
}

/// Get the current value for a camera field by menu index.
/// Returns None for non-value items (Reset).
pub fn camera_current_value(index: i32) -> Option<f32> {
    unsafe {
        match index {
            0 => Some(SESSION.sensitivity),
            2..=8 => SESSION.cam.get_field(index),
            _ => None,
        }
    }
}

/// Handle d-pad left/right stepping on the camera control menu.
/// Steps sensitivity (table), position (0.1*sens), rotation (1.0*sens capped at 3x), FOV (0.5).
/// This is the kizuna-derived (richer) version that steps ALL fields.
pub fn camera_dpad_step(menu: &engage::menu::BasicMenu<engage::menu::BasicMenuItem>) {
    unsafe {
        let idx = menu.select_index as i32;

        let changed = match idx {
            0 => {
                // Sensitivity: step through named presets
                let steps = crate::sensitivity_values();
                let result = crate::input::step_value_table_proportional(SESSION.sensitivity, &steps, 0.35);
                if result != SESSION.sensitivity {
                    SESSION.sensitivity = result;
                    true
                } else {
                    false
                }
            }
            2..=8 => {
                // Position/rotation/FOV: proportional stick + discrete d-pad
                let (dpad_step, stick_speed) = match idx {
                    2..=4 => (0.1 * SESSION.sensitivity, 0.0375 * SESSION.sensitivity),
                    5..=7 => (1.0, 0.75),
                    8 => (0.5, 0.375),
                    _ => (0.0, 0.0),
                };
                let (min, max) = match idx {
                    2..=4 => (POS_MIN, POS_MAX),
                    5..=7 => (f32::MIN, f32::MAX),  // no clamp — normalize_angle wraps after
                    8 => (FOV_MIN, FOV_MAX),
                    _ => (0.0, 0.0),
                };
                let current = SESSION.cam.get_field(idx).unwrap_or(0.0);
                let result = crate::input::step_value_proportional(current, min, max, dpad_step, stick_speed);
                // Rotation: wrap via modulo; position/FOV: result is already clamped by step_value_proportional
                let result = match idx {
                    5..=7 => normalize_angle(result),
                    _ => result,
                };
                if result != current {
                    SESSION.cam.set_field(idx, result);
                    apply_free_cam();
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

/// Apply a keyboard result to a camera field. Returns true if a value was applied.
pub fn apply_camera_keyboard_result(field: &CameraField, result: &str) -> bool {
    if result.is_empty() { return false; }
    let value = match result.parse::<f32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    unsafe {
        match field {
            CameraField::Sensitivity => { SESSION.sensitivity = value.clamp(SENS_MIN, SENS_MAX); }
            CameraField::PosX => SESSION.cam.position.x = value.clamp(POS_MIN, POS_MAX),
            CameraField::PosY => SESSION.cam.position.y = value.clamp(POS_MIN, POS_MAX),
            CameraField::PosZ => SESSION.cam.position.z = value.clamp(POS_MIN, POS_MAX),
            CameraField::Pitch => SESSION.cam.euler.x = value.clamp(ANGLE_MIN, ANGLE_MAX),
            CameraField::Yaw => SESSION.cam.euler.y = value.clamp(ANGLE_MIN, ANGLE_MAX),
            CameraField::Roll => SESSION.cam.euler.z = value.clamp(ANGLE_MIN, ANGLE_MAX),
            CameraField::Fov => SESSION.cam.fov = value.clamp(FOV_MIN, FOV_MAX),
        }
        if *field != CameraField::Sensitivity { apply_free_cam(); }
    }
    true
}

/// Convert a camera menu index (0-8) to a CameraField.
/// Index 1 (Reset) has no keyboard entry.
pub fn menu_index_to_field(index: i32) -> Option<CameraField> {
    match index {
        // 0 = Sensitivity — preset stepping only, no keyboard
        2 => Some(CameraField::PosX),
        3 => Some(CameraField::PosY),
        4 => Some(CameraField::PosZ),
        5 => Some(CameraField::Pitch),
        6 => Some(CameraField::Yaw),
        7 => Some(CameraField::Roll),
        8 => Some(CameraField::Fov),
        _ => None,
    }
}

/// Open the software keyboard for a camera field.
/// `parent` is the proc parent pointer. `field` identifies which camera property to edit.
/// Returns the initial text that was shown.
pub fn open_camera_keyboard(parent: *const u8, field: CameraField) -> Option<&'static Il2CppString> {
    let current_value = unsafe {
        match field {
            CameraField::Sensitivity => Some(SESSION.sensitivity),
            CameraField::PosX => Some(SESSION.cam.position.x),
            CameraField::PosY => Some(SESSION.cam.position.y),
            CameraField::PosZ => Some(SESSION.cam.position.z),
            CameraField::Pitch => Some(SESSION.cam.euler.x),
            CameraField::Yaw => Some(SESSION.cam.euler.y),
            CameraField::Roll => Some(SESSION.cam.euler.z),
            CameraField::Fov => Some(SESSION.cam.fov),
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

/// Reset a camera field to a source state. Handles indices 1-8 (Reset All, individual fields).
/// Index 0 (Sensitivity) is NOT handled here — callers handle it inline.
/// `source` provides the values to reset to. The caller is responsible for setting roll
/// (euler.z) appropriately (e.g. 0.0 for X-reset, scene value for Y-reset).
pub fn camera_reset_field(
    index: i32,
    source: &FreeCamState,
    menu: Option<&BasicMenu<BasicMenuItem>>,
    item: &BasicMenuItem,
) -> BasicMenuResult {
    unsafe {
        match index {
            1 => {
                // Reset all camera values
                SESSION.cam.position = source.position;
                SESSION.cam.euler = source.euler;
                SESSION.cam.fov = source.fov;
                if let Some(menu) = menu {
                    for item in menu.menu_item_list.iter() {
                        item.rebuild_text();
                    }
                }
            }
            2..=8 => {
                if let Some(v) = source.get_field(index) {
                    SESSION.cam.set_field(index, v);
                }
                item.rebuild_text();
            }
            _ => return BasicMenuResult::new(),
        }
        apply_free_cam();
    }
    BasicMenuResult::se_cursor()
}

// ============================================
// Unified CameraControlItem (shared by Somniel + Kizuna)
// ============================================

/// Number of camera menu items per path.
/// Somniel has 10 (index 9 = Take Photo), Kizuna has 9.
pub(crate) fn camera_item_count() -> usize {
    unsafe {
        match crate::state::PHOTO_PATH {
            PhotoPath::Somniel => 10,
            PhotoPath::Kizuna => 9,
        }
    }
}

/// Whether the camera "Reset" row (index 1) should show "Reset (X/Y)" instead of "Reset (X)".
/// Somniel: true when a scene has been loaded. Kizuna: true when a spot cam has been loaded.
unsafe fn has_y_reset_source() -> bool {
    SESSION.cam_last_scene.is_some()
}

pub(crate) struct CameraControlItem;
impl BasicMenuItemMethods for CameraControlItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        unsafe {
            match this.index {
                9 if crate::state::PHOTO_PATH == PhotoPath::Somniel => Mess::get("MID_PFC_CAM_PHOTO"),
                1 if has_y_reset_source() => Mess::get("MID_PFC_CAM_RESET_XY"),
                _ => camera_get_name(this.index),
            }
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            match this.index {
                1 => return BasicMenuResult::new(),  // Reset: use X/Y buttons
                9 if crate::state::PHOTO_PATH == PhotoPath::Somniel => {
                    // Take Photo — start capture countdown
                    println!("[PhotoMode+] Take Photo: starting 5-frame capture countdown");
                    crate::state::SESSION.capture_countdown = 5;
                    crate::close_menus_and_titlebar();
                    // Wait for A release before entering FreeCam (countdown runs in FreeCam)
                    crate::state::PHOTO_STATE = crate::state_machine::PhotoState::Transition(
                        crate::state_machine::TransitionContext {
                            target: crate::state_machine::TransitionTarget::FreeCam,
                            waiting_for: crate::state_machine::ButtonMask::A,
                        },
                    );
                    crate::show_keyhelp(crate::types::MenuMode::None);
                    return BasicMenuResult::se_decide();
                }
                _ => {}
            }

            // For numerical fields (0, 2-8), open keyboard
            if let Some(field) = menu_index_to_field(this.index) {
                let path = crate::state::PHOTO_PATH;
                match path {
                    PhotoPath::Somniel => {
                        println!("[PhotoMode+] Camera field {:?} keyboard opening (Somniel)", field);
                        let kb_ctx = crate::state_machine::KeyboardContext::for_camera_field(
                            field, crate::state::GLOBAL_FRAME,
                        );
                        crate::state::PHOTO_STATE = crate::state_machine::PhotoState::Keyboard(kb_ctx);
                        crate::close_menus_and_titlebar();
                        let parent = crate::photo_core::get_menu_parent_ptr();
                        open_camera_keyboard(parent, field);
                        crate::photo_core::track_somniel_child();
                    }
                    PhotoPath::Kizuna => {
                        // Sensitivity (index 0) is d-pad only in kizuna
                        if this.index == 0 { return BasicMenuResult::new(); }
                        use crate::state_machine::ButtonMask;
                        use crate::kizuna_state::*;
                        crate::state::KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                            target: KizunaTransitionTarget::OpenCameraKeyboard { field },
                            waiting_for: ButtonMask::A,
                            return_to: KizunaReturnTarget::FreeCam,
                        });
                    }
                }
            }
        }
        BasicMenuResult::new()
    }
}

/// XCall: reset to original/entrance camera state
extern "C" fn camera_x_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if this.index == 0 {
            SESSION.sensitivity = 1.0;
            this.rebuild_text();
            return BasicMenuResult::se_cursor();
        }

        let mut original = match crate::state::SESSION.cam_original {
            Some(o) => o,
            None => return BasicMenuResult::se_miss(),
        };
        original.euler.z = 0.0;  // Roll always resets to 0

        camera_reset_field(this.index, &original, crate::state::SESSION.camera_menu, this)
    }
}

/// YCall: reset to last loaded scene/spot
extern "C" fn camera_y_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if this.index == 0 { return BasicMenuResult::se_miss(); }

        match SESSION.cam_last_scene {
            Some(state) => camera_reset_field(this.index, &state, SESSION.camera_menu, this),
            None => BasicMenuResult::se_miss(),
        }
    }
}

pub(crate) fn patch_camera_control_vtable(item: &mut BasicMenuItem) {
    let path = unsafe { crate::state::PHOTO_PATH };
    let b_call_fn: extern "C" fn(&mut BasicMenuItem, OptionalMethod) -> BasicMenuResult = match path {
        PhotoPath::Somniel => crate::custom_b_call,
        PhotoPath::Kizuna => crate::kizuna_mode::kizuna_b_call,
    };
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = b_call_fn as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("XCall")
        .map(|method| method.method_ptr = camera_x_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("YCall")
        .map(|method| method.method_ptr = camera_y_call as *mut u8);
}

/// Unified camera control menu open function — works for both Somniel and Kizuna paths.
/// `kizuna_return_to`: for Kizuna path, where to return when closing. Ignored for Somniel.
pub(crate) unsafe fn open_camera_menu_with_return(kizuna_return_to: crate::kizuna_state::KizunaReturnTarget) {
    let path = crate::state::PHOTO_PATH;

    // Guards
    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::PhotoState;
            use crate::types::MenuMode;
            if matches!(crate::state::PHOTO_STATE, PhotoState::Menu(ref ctx) if ctx.mode == MenuMode::CameraControl) {
                return;
            }
        }
        PhotoPath::Kizuna => {
            if crate::state::is_kizuna_menu_active() { return; }
        }
    }

    if let Some(menu) = crate::state::SESSION.camera_menu.take() {
        menu.close_anime_all();
    }

    let parent = match crate::photo_core::get_menu_parent() {
        Some(p) => p,
        None => return,
    };
    let item_count = camera_item_count();
    let menu = match crate::build_menu_with_parent::<CameraControlItem>(
        item_count, patch_camera_control_vtable, parent, "CameraControlMenu",
    ) {
        Some(m) => m,
        None => return,
    };
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    crate::state::SESSION.camera_menu = Some(menu);

    match path {
        PhotoPath::Somniel => {
            use crate::state_machine::{PhotoState, MenuContext};
            use crate::types::MenuMode;
            let ctx = MenuContext::new(MenuMode::CameraControl)
                .with_camera_backup(SESSION.cam);
            crate::state::PHOTO_STATE = PhotoState::Menu(ctx);
            crate::open_titlebar("MID_PFC_TITLE_CAM_CTRL", "MID_PFC_HELP_ADJUST");
            crate::show_keyhelp(MenuMode::CameraControl);
            println!("[PhotoMode+] Camera control menu opened (Somniel)");
        }
        PhotoPath::Kizuna => {
            use crate::kizuna_state::*;
            crate::state::KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::new(
                KizunaMenuMode::Camera,
                kizuna_return_to,
            ));
            crate::kizuna_mode::transition_kizuna_ui();
            println!("[PhotoMode+] Camera control menu opened");
        }
    }
}

/// Convenience wrapper: open camera menu with default return target (FreeCam).
pub(crate) unsafe fn open_camera_menu() {
    open_camera_menu_with_return(crate::kizuna_state::KizunaReturnTarget::FreeCam);
}
