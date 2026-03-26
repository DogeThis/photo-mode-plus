//! Kizuna list menus — locator, spot, and scene pickers.
//!
//! Extracted from kizuna_mode.rs (Step 5 of file reorganization).
//! Contains shared helpers to deduplicate the near-identical menu boilerplate.

use unity::prelude::*;
use engage::mess::Mess;
use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuItemAttribute, BasicMenuResult};
use crate::state::{
    SESSION, KIZUNA, KIZUNA_STATE, KizunaState, is_kizuna_menu_active,
    KizunaTransitionTarget, KizunaTransitionContext, KizunaMenuMode, KizunaReturnTarget, KizunaMenuContext,
    KIZUNA_SPOT_NAMES, KIZUNA_LOADED_SPOTS, KIZUNA_PENDING_SPOT_APPLY,
};
use crate::state_machine::ButtonMask;
use crate::camera::apply_free_cam;

// ============================================
// Statics
// ============================================

pub(crate) static mut KIZUNA_SPOT_LIST_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;
pub(crate) static mut KIZUNA_SCENE_LIST_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;
pub(crate) static mut KIZUNA_LOCATOR_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;
pub(crate) static mut KIZUNA_TOD_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;

// ============================================
// Shared Helpers
// ============================================

/// Shared B-cancel logic for all three list menus.
/// Restores the saved preview camera, runs an optional cleanup closure, and transitions to FreeCam.
unsafe fn list_b_call_common(cleanup: impl FnOnce()) -> BasicMenuResult {
    if let Some(saved) = KIZUNA.saved_cam_for_preview.take() {
        SESSION.cam = saved;
        apply_free_cam();
    }
    cleanup();
    KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
        target: KizunaTransitionTarget::FreeCam,
        waiting_for: ButtonMask::B,
        return_to: KizunaReturnTarget::FreeCam,
    });
    BasicMenuResult::new()
}

/// Shared camera preview from a CameraState (used by spot + scene on_select).
unsafe fn preview_camera_from_saved_camera(cam: &crate::types::CameraState) {
    SESSION.cam = cam.into();
    apply_free_cam();
}

/// Shared menu-open boilerplate for all three list menus.
unsafe fn open_kizuna_list_menu<T: BasicMenuItemMethods>(
    count: usize,
    patch_fn: fn(&mut BasicMenuItem),
    menu_name: &str,
    menu_slot: &mut Option<&'static BasicMenu<BasicMenuItem>>,
    mode: KizunaMenuMode,
    return_to: KizunaReturnTarget,
) {
    if is_kizuna_menu_active() {
        println!("[PhotoMode+] {}: menu already active, skipping", menu_name);
        return;
    }
    if count == 0 {
        println!("[PhotoMode+] {}: no items to show", menu_name);
        return;
    }
    KIZUNA.saved_cam_for_preview = Some(SESSION.cam.clone());

    if let Some(menu) = build_kizuna_menu::<T>(count, patch_fn, menu_name) {
        *menu_slot = Some(menu);
        KIZUNA_STATE = KizunaState::Menu(KizunaMenuContext::new(mode, return_to));
        crate::kizuna_mode::transition_kizuna_ui();
        println!("[PhotoMode+] {} opened ({} items)", menu_name, count);
    }
}

/// Patch BCall + OnSelect vtable slots on a menu item.
macro_rules! patch_list_vtable {
    ($item:expr, $b_call:expr, $on_select:expr) => {
        $item.get_class_mut()
            .get_virtual_method_mut("BCall")
            .map(|m| m.method_ptr = $b_call as *mut u8);
        $item.get_class_mut()
            .get_virtual_method_mut("OnSelect")
            .map(|m| m.method_ptr = $on_select as *mut u8);
    };
}

/// Build a kizuna menu: delegates to shared builder, then applies x-offset.
unsafe fn build_kizuna_menu<T: BasicMenuItemMethods>(
    count: usize,
    patch_fn: fn(&mut BasicMenuItem),
    menu_name: &str,
) -> Option<&'static BasicMenu<BasicMenuItem>> {
    let parent = crate::kizuna_mode::get_kizuna_menu_parent();
    let menu = crate::build_menu_with_parent::<T>(count, patch_fn, parent, menu_name)?;
    crate::bindings::basic_menu_set_x(menu, crate::MENU_OFFSETS[crate::MENU_OFFSET_INDEX], None);
    Some(menu)
}

// ============================================
// Kizuna Locator Menu (Jump to Spot submenu)
// ============================================

extern "C" fn kizuna_locator_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe { list_b_call_common(|| {}) }
}

extern "C" fn kizuna_locator_on_select(this: &mut BasicMenuItem, _method_info: OptionalMethod) {
    unsafe {
        let idx = this.index as usize;
        if idx >= crate::state::KIZUNA.locators.len() { return; }
        let loc = &crate::state::KIZUNA.locators[idx];
        set_preview_camera_for_locator(loc);
        apply_free_cam();
    }
}

/// Set camera to a cinematic preview angle for a locator point.
/// Positions camera behind and above, looking down at 30 degrees.
/// Also resets FOV and roll to defaults.
unsafe fn set_preview_camera_for_locator(loc: &crate::state::LocatorPoint) {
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
    SESSION.cam.fov = 60.0; // reset FOV to default
}

fn patch_kizuna_locator_vtable(item: &mut BasicMenuItem) {
    patch_list_vtable!(item, kizuna_locator_b_call, kizuna_locator_on_select);
}

struct KizunaLocatorItem;
impl BasicMenuItemMethods for KizunaLocatorItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        unsafe {
            let idx = this.index as usize;
            if idx < crate::state::KIZUNA.locators.len() {
                let loc = &crate::state::KIZUNA.locators[idx];
                let label = format!("{} {} ({:.0}, {:.0}, {:.0})",
                    Mess::get("MID_PFC_LOC_SPOT"),
                    idx + 1, loc.position.x, loc.position.y, loc.position.z);
                label.into()
            } else {
                "???".into()
            }
        }
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuItemAttribute {
        unsafe {
            let item_index = if this.index < 0 {
                *(&this.index as *const i32).offset(1)
            } else {
                this.index
            };
            if item_index as usize == crate::state::KIZUNA.locator_index {
                BasicMenuItemAttribute::Disable
            } else {
                BasicMenuItemAttribute::Enable
            }
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::se_miss();
        }
        unsafe {
            // Clear saved preview state — we're committing to this spot
            KIZUNA.saved_cam_for_preview = None;
            crate::locators::hop_to_locator(this.index as usize);
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::FreeCam,
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        BasicMenuResult::new()
    }
}

/// Open the locator hop menu with camera preview.
pub(crate) unsafe fn open_kizuna_locator_menu(return_to: KizunaReturnTarget) {
    let count = crate::state::KIZUNA.locators.len();
    open_kizuna_list_menu::<KizunaLocatorItem>(
        count, patch_kizuna_locator_vtable, "KizunaLocatorMenu",
        &mut KIZUNA_LOCATOR_MENU, KizunaMenuMode::Locator, return_to,
    );
}

// ============================================
// Kizuna Photo Spot List Menu
// ============================================

extern "C" fn kizuna_spot_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    println!("[PhotoMode+] spot_b_call");
    unsafe { list_b_call_common(|| { KIZUNA_LOADED_SPOTS.lock().unwrap().clear(); }) }
}

extern "C" fn kizuna_spot_on_select(this: &mut BasicMenuItem, _method_info: OptionalMethod) {
    unsafe {
        let idx = this.index as usize;
        println!("[PhotoMode+] spot_on_select idx={}", idx);
        let loaded = KIZUNA_LOADED_SPOTS.lock().unwrap();
        if idx >= loaded.len() {
            println!("[PhotoMode+] spot_on_select: idx out of range (loaded={})", loaded.len());
            return;
        }
        if let Some(ref spot) = loaded[idx] {
            preview_camera_from_saved_camera(&spot.camera);
            println!("[PhotoMode+] spot_on_select: preview applied");
        } else {
            println!("[PhotoMode+] spot_on_select: spot at idx {} was None", idx);
        }
    }
}

extern "C" fn kizuna_spot_x_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if matches!(KIZUNA_STATE, KizunaState::Transition(_)) {
            return BasicMenuResult::new();
        }
        let idx = this.index as usize;
        let names = KIZUNA_SPOT_NAMES.lock().unwrap();
        if idx >= names.len() { return BasicMenuResult::se_miss(); }
        drop(names);
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenDeleteSpotDialog(idx),
            waiting_for: ButtonMask::X,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
    BasicMenuResult::new()
}

extern "C" fn kizuna_spot_y_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if matches!(KIZUNA_STATE, KizunaState::Transition(_)) {
            return BasicMenuResult::new();
        }
        let idx = this.index as usize;
        let names = KIZUNA_SPOT_NAMES.lock().unwrap();
        if idx >= names.len() { return BasicMenuResult::se_miss(); }
        drop(names);
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenRenameSpotKeyboard(idx),
            waiting_for: ButtonMask::Y,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
    BasicMenuResult::new()
}

fn patch_kizuna_spot_vtable(item: &mut BasicMenuItem) {
    patch_list_vtable!(item, kizuna_spot_b_call, kizuna_spot_on_select);
    item.get_class_mut()
        .get_virtual_method_mut("XCall")
        .map(|m| m.method_ptr = kizuna_spot_x_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("YCall")
        .map(|m| m.method_ptr = kizuna_spot_y_call as *mut u8);
}

struct KizunaSpotListItem;
impl BasicMenuItemMethods for KizunaSpotListItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        let idx = this.index as usize;
        let names = KIZUNA_SPOT_NAMES.lock().unwrap();
        if idx < names.len() {
            names[idx].as_str().into()
        } else {
            "???".into()
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            let idx = this.index as usize;
            println!("[PhotoMode+] spot_a_call idx={}", idx);
            let loaded = KIZUNA_LOADED_SPOTS.lock().unwrap();
            if idx >= loaded.len() {
                println!("[PhotoMode+] spot_a_call: idx out of range");
                return BasicMenuResult::se_miss();
            }
            if let Some(spot) = loaded[idx].clone() {
                drop(loaded); // release lock before further mutation
                // Clear saved preview — we're committing to this spot
                KIZUNA.saved_cam_for_preview = None;
                // Apply camera immediately for visual feedback
                crate::scenes::apply_spot_camera(&spot);
                // Track camera for Y-reset in camera menu
                SESSION.cam_last_scene = Some(SESSION.cam);
                // Store spot for proc-based position apply (waits for loading)
                let name = spot.name.clone();
                *KIZUNA_PENDING_SPOT_APPLY.lock().unwrap() = Some(spot);
                KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                    target: KizunaTransitionTarget::ApplySpot,
                    waiting_for: ButtonMask::A,
                    return_to: KizunaReturnTarget::FreeCam,
                });
                println!("[PhotoMode+] Loaded photo spot: {}", name);
            } else {
                println!("[PhotoMode+] spot_a_call: spot at idx {} was None", idx);
                return BasicMenuResult::se_miss();
            }
        }
        BasicMenuResult::new()
    }
}

/// Open the photo spot list menu.
pub(crate) unsafe fn open_kizuna_spot_list_menu(return_to: KizunaReturnTarget) {
    let count = KIZUNA_SPOT_NAMES.lock().unwrap().len();
    open_kizuna_list_menu::<KizunaSpotListItem>(
        count, patch_kizuna_spot_vtable, "KizunaSpotListMenu",
        &mut KIZUNA_SPOT_LIST_MENU, KizunaMenuMode::SpotList, return_to,
    );
}

// ============================================
// Kizuna Scene List Menu
// ============================================

extern "C" fn kizuna_scene_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    println!("[PhotoMode+] scene_b_call");
    unsafe { list_b_call_common(|| { crate::state::KIZUNA_LOADED_SCENES.lock().unwrap().clear(); }) }
}

extern "C" fn kizuna_scene_on_select(this: &mut BasicMenuItem, _method_info: OptionalMethod) {
    unsafe {
        let idx = this.index as usize;
        let loaded = crate::state::KIZUNA_LOADED_SCENES.lock().unwrap();
        if idx >= loaded.len() { return; }
        if let Some(ref scene) = loaded[idx] {
            preview_camera_from_saved_camera(&scene.camera);
        }
    }
}

extern "C" fn kizuna_scene_x_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if matches!(KIZUNA_STATE, KizunaState::Transition(_)) {
            return BasicMenuResult::new();
        }
        let idx = this.index as usize;
        let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
        if idx >= names.len() { return BasicMenuResult::se_miss(); }
        drop(names);
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenDeleteSceneDialog(idx),
            waiting_for: ButtonMask::X,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
    BasicMenuResult::new()
}

extern "C" fn kizuna_scene_y_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        if matches!(KIZUNA_STATE, KizunaState::Transition(_)) {
            return BasicMenuResult::new();
        }
        let idx = this.index as usize;
        let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
        if idx >= names.len() { return BasicMenuResult::se_miss(); }
        drop(names);
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenRenameSceneKeyboard(idx),
            waiting_for: ButtonMask::Y,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
    BasicMenuResult::new()
}

fn patch_kizuna_scene_vtable(item: &mut BasicMenuItem) {
    patch_list_vtable!(item, kizuna_scene_b_call, kizuna_scene_on_select);
    item.get_class_mut()
        .get_virtual_method_mut("XCall")
        .map(|m| m.method_ptr = kizuna_scene_x_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("YCall")
        .map(|m| m.method_ptr = kizuna_scene_y_call as *mut u8);
}

struct KizunaSceneListItem;
impl BasicMenuItemMethods for KizunaSceneListItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        let idx = this.index as usize;
        let names = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap();
        if idx < names.len() {
            names[idx].as_str().into()
        } else {
            "???".into()
        }
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            // Guard: skip if already transitioning (prevents multi-fire while A is held)
            if matches!(KIZUNA_STATE, KizunaState::Transition(_)) {
                return BasicMenuResult::new();
            }
            let idx = this.index as usize;
            println!("[PhotoMode+] scene_a_call idx={}", idx);
            let loaded = crate::state::KIZUNA_LOADED_SCENES.lock().unwrap();
            if idx >= loaded.len() {
                return BasicMenuResult::se_miss();
            }
            if let Some(scene) = loaded[idx].clone() {
                drop(loaded);
                KIZUNA.saved_cam_for_preview = None;
                crate::state::KIZUNA.last_loaded_scene_index = Some(idx);
                // Track camera for Y-reset in camera menu
                SESSION.cam_last_scene = Some((&scene.camera).into());
                // Store scene for restore proc
                crate::state::PENDING_RESTORE_SCENE = Some(scene);
                KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                    target: KizunaTransitionTarget::ApplyScene,
                    waiting_for: ButtonMask::A,
                    return_to: KizunaReturnTarget::FreeCam,
                });
                println!("[PhotoMode+] Loading kizuna scene idx={}", idx);
            } else {
                return BasicMenuResult::se_miss();
            }
        }
        BasicMenuResult::new()
    }
}

/// Open the kizuna scene list menu.
pub(crate) unsafe fn open_kizuna_scene_list_menu(return_to: KizunaReturnTarget) {
    let count = crate::state::KIZUNA_SCENE_NAMES.lock().unwrap().len();
    open_kizuna_list_menu::<KizunaSceneListItem>(
        count, patch_kizuna_scene_vtable, "KizunaSceneListMenu",
        &mut KIZUNA_SCENE_LIST_MENU, KizunaMenuMode::SceneList, return_to,
    );
}

// ============================================
// Kizuna Time of Day Menu
// ============================================

extern "C" fn kizuna_tod_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
            target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::Light),
            waiting_for: ButtonMask::B,
            return_to: KizunaReturnTarget::FreeCam,
        });
    }
    BasicMenuResult::new()
}

fn patch_kizuna_tod_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|m| m.method_ptr = kizuna_tod_b_call as *mut u8);
}

struct KizunaTimeOfDayItem;
impl BasicMenuItemMethods for KizunaTimeOfDayItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, method_info: OptionalMethod) -> &'static Il2CppString {
        crate::time_of_day::tod_get_name(this, method_info)
    }

    extern "C" fn build_attributes(this: &mut BasicMenuItem, method_info: OptionalMethod) -> BasicMenuItemAttribute {
        crate::time_of_day::tod_build_attributes(this, method_info)
    }

    extern "C" fn a_call(this: &'static mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        if this.is_attribute_disable() {
            return BasicMenuResult::new();
        }
        crate::time_of_day::change_time_of_day(this.index);
        unsafe {
            KIZUNA_STATE = KizunaState::Transition(KizunaTransitionContext {
                target: KizunaTransitionTarget::OpenMenu(KizunaMenuMode::Light),
                waiting_for: ButtonMask::A,
                return_to: KizunaReturnTarget::FreeCam,
            });
        }
        BasicMenuResult::new()
    }
}

/// Open the kizuna time of day menu.
pub(crate) unsafe fn open_kizuna_tod_menu(return_to: KizunaReturnTarget) {
    open_kizuna_list_menu::<KizunaTimeOfDayItem>(
        4, patch_kizuna_tod_vtable, "KizunaTodMenu",
        &mut KIZUNA_TOD_MENU, KizunaMenuMode::TimeOfDay, return_to,
    );
}
