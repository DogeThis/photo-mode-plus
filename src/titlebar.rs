//! Titlebar UI management — header text + character face icon.
//!
//! Handles opening/closing the game's titlebar header with localized text,
//! slot indicators (e.g. "Character Control - 1/4"), and a character face
//! thumbnail icon anchored to the right side of the title.

use crate::state::SESSION;
use crate::bindings::{
    titlebar_get_instance, titlebar_open_header,
    gameobject_get_transform, gameobject_set_active,
};
use engage::mess::Mess;
use unity::prelude::*;
use unity::il2cpp::Il2CppType;

/// Track which titlebar MIDs to show (so L/R cycling keeps the right sub-menu title).
pub(crate) static mut SLOT_TITLEBAR: (&str, &str) = ("", "MID_PFC_HELP_CHR_CTRL");

/// Open titlebar with localized title and help strings
pub(crate) fn open_titlebar(title_mid: &str, help_mid: &str) {
    unsafe {
        let titlebar = titlebar_get_instance(None);
        if !titlebar.is_null() {
            titlebar_open_header(titlebar, Mess::get(title_mid), Mess::get(help_mid), std::ptr::null(), None);
        }
    }
}

/// Open titlebar with slot indicator appended: "Title - 1".
/// Also shows the character's face thumbnail icon on the titlebar.
pub(crate) fn open_titlebar_with_slot(title_mid: &str, help_mid: &str) {
    unsafe {
        let slot_display = SESSION.char_slot + 1;

        let title: &'static Il2CppString = if title_mid.is_empty() {
            format!("{}", slot_display).into()
        } else {
            format!("{} - {}", Mess::get(title_mid), slot_display).into()
        };

        let titlebar = titlebar_get_instance(None);
        if !titlebar.is_null() {
            titlebar_open_header(titlebar, title, Mess::get(help_mid), std::ptr::null(), None);
            update_titlebar_face_icon(titlebar, SESSION.char_slot);
        }
    }
}

/// Update the titlebar to show current character slot info with the active sub-menu title.
pub(crate) fn update_character_control_titlebar() {
    unsafe {
        open_titlebar_with_slot(SLOT_TITLEBAR.0, SLOT_TITLEBAR.1);
    }
}

// ============================================
// Face Icon on Titlebar
// ============================================

/// Cached pointer to the face icon Image GameObject we create on the titlebar.
static mut TITLEBAR_FACE_ICON_GO: *const u8 = std::ptr::null();
/// Cached System.Type for UnityEngine.UI.Image (avoids repeated lookup).
static mut IMAGE_TYPE_PTR: *const u8 = std::ptr::null();

/// Get (or cache) the System.Type pointer for UnityEngine.UI.Image.
unsafe fn get_image_type() -> *const u8 {
    if IMAGE_TYPE_PTR.is_null() {
        let image_class = Il2CppClass::from_name("UnityEngine.UI", "Image")
            .expect("[PhotoMode+] Failed to find Image class");
        let image_type = Il2CppType::get_object(image_class.get_type())
            .expect("[PhotoMode+] Failed to get Image type object");
        IMAGE_TYPE_PTR = image_type as *const _ as *const u8;
    }
    IMAGE_TYPE_PTR
}

/// Create the face icon GameObject (once), or return the cached one.
unsafe fn ensure_titlebar_face_icon() -> *const u8 {
    if !TITLEBAR_FACE_ICON_GO.is_null() {
        return TITLEBAR_FACE_ICON_GO;
    }

    // Create new GameObject
    let go_class = Il2CppClass::from_name("UnityEngine", "GameObject")
        .expect("[PhotoMode+] Failed to find GameObject class");
    let go: &'static mut u8 = unity::il2cpp::instantiate_class(go_class)
        .expect("[PhotoMode+] Failed to allocate face icon GO");
    let go_ptr = go as *mut u8 as *const u8;
    let name_str: &Il2CppString = "PhotoModeFaceIcon".into();
    crate::bindings::gameobject_ctor_with_name(go_ptr, name_str, None);

    // Add Image component with preserveAspect to prevent distortion
    let image = crate::bindings::gameobject_add_component(go_ptr, get_image_type(), None);
    if !image.is_null() {
        crate::bindings::image_set_preserve_aspect(image, true, None);
    }

    // Add LayoutElement to prevent parent HorizontalLayoutGroup from stretching the icon.
    // Set preferred size to our target dimensions and flexible size to 0 (don't expand).
    let layout_class = Il2CppClass::from_name("UnityEngine.UI", "LayoutElement")
        .expect("[PhotoMode+] Failed to find LayoutElement class");
    let layout_type = Il2CppType::get_object(layout_class.get_type())
        .expect("[PhotoMode+] Failed to get LayoutElement type object");
    let layout_elem = crate::bindings::gameobject_add_component(go_ptr, layout_type as *const _ as *const u8, None);
    if !layout_elem.is_null() {
        crate::bindings::layout_element_set_preferred_width(layout_elem, 188.0, None);
        crate::bindings::layout_element_set_preferred_height(layout_elem, 74.0, None);
        crate::bindings::layout_element_set_flexible_width(layout_elem, 0.0, None);
        crate::bindings::layout_element_set_flexible_height(layout_elem, 0.0, None);
    }

    println!("[PhotoMode+] Created titlebar face icon GO");
    TITLEBAR_FACE_ICON_GO = go_ptr;
    go_ptr
}

/// Re-parent the face icon to the CURRENT title root and configure its RectTransform.
/// Must be called after OpenHeader (which may swap m_CurrentTitle via TransitTitleAnim crossfade).
unsafe fn reparent_face_icon_to_current_title(titlebar: *const u8, go: *const u8) {
    // TitleBar.m_CurrentTitle at offset 0x50
    let current_title = *(titlebar.add(0x50) as *const *const u8);
    if current_title.is_null() { return; }

    // TitleBar.Title.Root at offset 0x10
    let title_root = *(current_title.add(0x10) as *const *const u8);
    if title_root.is_null() { return; }

    let go_transform = gameobject_get_transform(go, None);
    let root_transform = gameobject_get_transform(title_root, None);
    crate::bindings::transform_set_parent_worldstays(go_transform, root_transform, false, None);

    // Anchor to right side of title root, vertically centered
    let rt = go_transform;
    crate::bindings::rect_transform_set_anchor_min(rt, &[1.0, 0.5], None);
    crate::bindings::rect_transform_set_anchor_max(rt, &[1.0, 0.5], None);
    crate::bindings::rect_transform_set_size_delta(rt, &[188.0, 74.0], None);
    crate::bindings::rect_transform_set_anchored_position(rt, &[104.0, 0.0], None);
}

/// Update the face icon sprite for the given slot. Shows/hides based on sprite availability.
/// Re-parents to current title root each time (handles titlebar crossfade between Title0/Title1).
unsafe fn update_titlebar_face_icon(titlebar: *const u8, slot: usize) {
    let go = ensure_titlebar_face_icon();
    if go.is_null() { return; }

    let sprite = crate::char_control::get_slot_face_sprite(slot);
    if sprite.is_null() {
        gameobject_set_active(go, false, None);
    } else {
        // Re-parent to whichever title root is currently active
        reparent_face_icon_to_current_title(titlebar, go);
        gameobject_set_active(go, true, None);
        let image = crate::bindings::gameobject_get_component(go, get_image_type(), None);
        if !image.is_null() {
            crate::bindings::image_set_sprite(image, sprite, None);
        }
    }
}

/// Hide the face icon (when leaving character control).
pub(crate) unsafe fn hide_titlebar_face_icon() {
    if !TITLEBAR_FACE_ICON_GO.is_null() {
        gameobject_set_active(TITLEBAR_FACE_ICON_GO, false, None);
    }
}
