//! Photography mode structs and bindings
//! Handles PhotographSequence, DisposManager, DisposInfo, and PauseData

use unity::prelude::*;
use unity::system::List;
use engage::proc::{Bindable, ProcInstFields};
use engage::gamedata::accessory::AccessoryData;
use engage::gamedata::item::ItemData;

// ============================================
// Photography Mode Structs
// ============================================

#[repr(C)]
pub struct PhotographCameraController {
    pub base: [u8; 0x10],
    pub m_is_enable: bool,
    pub m_is_photograph_mode: bool,
    _padding: [u8; 0x6],
    pub m_parameter_list: *const u8,
    pub m_current_parameter: *const u8,
    pub m_move_x: *const u8,
    pub m_move_y: *const u8,
    pub m_angle_y: *const u8,
    pub m_fov: *const u8,
    pub m_dispos_manager: *const u8,
}

#[unity::class("App", "PhotographSequence")]
pub struct PhotographSequence {
    pub proc: ProcInstFields,
    pub m_reserved_label: i32,
    _padding0: u32,
    pub m_all_menu_content: *const u8,
    pub m_spot_obj: *const u8,
    pub m_dispos_manager: *const u8,
    pub m_camera_controller: *const PhotographCameraController,
    pub m_animal_locator_list: *const u8,
}

impl AsRef<ProcInstFields> for PhotographSequence {
    fn as_ref(&self) -> &ProcInstFields {
        &self.proc
    }
}

impl AsMut<ProcInstFields> for PhotographSequence {
    fn as_mut(&mut self) -> &mut ProcInstFields {
        &mut self.proc
    }
}

impl Bindable for PhotographSequence {}

// PhotographDisposManager - manages all character slots
#[repr(C)]
pub struct PhotographDisposManager {
    pub base: [u8; 0x10],
    pub m_dispos_info_list: *const u8,
    pub m_current_dispos_info: *const PhotographDisposInfo,
    pub m_is_record_dispos: bool,
    _pad0: [u8; 0x7],
    pub m_character_id_old: *const Il2CppString,
    pub m_pause_data_old: *const PhotographPauseData,
    pub m_dispos_effect_list: *const u8,
    pub m_body_acc_data_old: *const u8,
    pub m_face_acc_data_old: *const u8,
    pub m_weapon_data_old: *const u8,
}

// PhotographDisposInfo - single character slot state
#[repr(C)]
pub struct PhotographDisposInfo {
    pub base: [u8; 0x10],
    pub body_acc_data_list: *const u8,
    pub body_acc_data: *const AccessoryData,
    pub face_acc_data_list: *const u8,
    pub face_acc_data: *const AccessoryData,
    pub weapon_data_list: *const u8,
    pub weapon_data: *const ItemData,
    pub m_is_visible: bool,
    _pad0: [u8; 0x7],
    pub m_locator: *const u8,
    pub m_look_target: *const u8,
    pub m_pause_group_name_list: *const u8,
    pub m_anime_controller_dic: *const u8,
    pub m_flag: *const u8,
    pub m_is_loading_character: bool,
    _pad1: [u8; 0x7],
    pub m_character_id_list: *const u8,
    pub m_current_character_id: *const Il2CppString,
    pub m_character_type: i32,
    _pad2: [u8; 0x4],
    pub m_character_cmp: *const u8,
    pub m_is_look_at_camera: bool,
    _pad3: [u8; 0x3],
    pub m_look_at_rate: f32,
    pub m_look_at_ik_eye: *const u8,
    pub m_look_at_ik_body: *const u8,
    pub m_pause_data_list: *const u8,
    pub m_current_pause_data: *const PhotographPauseData,
}

// PhotographPauseData - pose data (extends StructDataArray<T>)
#[repr(C)]
pub struct PhotographPauseData {
    pub base: [u8; 0x28],              // Il2CppObject header + StructDataArray base
    pub m_pause_name: *const Il2CppString,
    pub m_no: i32,
    _pad0: i32,
    pub m_mid: *const Il2CppString,
    pub m_anime_frame: i32,
    _pad1: i32,
    pub m_face_anime: *const Il2CppString,
    pub m_chara_id_list: *const u8,
}

// ============================================
// PhotographDisposManager Bindings
// ============================================

#[skyline::from_offset(0x268e880)]
pub fn dispos_manager_get_dispos_info_list(this: *const PhotographDisposManager, method_info: OptionalMethod) -> Option<&'static List<PhotographDisposInfo>>;

/// EditDispos - apply character setup to current slot
/// Parameter order: characterId, pauseData, weaponData, bodyAcc, faceAcc, isRandom
#[skyline::from_offset(0x268f170)]
pub fn dispos_manager_edit_dispos(
    this: *const PhotographDisposManager,
    character_id: Option<&Il2CppString>,
    pause_data: *const PhotographPauseData,
    weapon_data: *const ItemData,
    body_acc_data: *const AccessoryData,
    face_acc_data: *const AccessoryData,
    is_random: bool,
    method_info: OptionalMethod,
);

// ============================================
// PhotographDisposInfo Bindings
// ============================================

#[skyline::from_offset(0x268a060)]
pub fn dispos_info_get_pause_data_list(this: *const PhotographDisposInfo, method_info: OptionalMethod) -> Option<&'static List<PhotographPauseData>>;

/// SetUpCharacter - setup character directly on a DisposInfo (avoids visibility side-effects)
#[skyline::from_offset(0x268b200)]
pub fn dispos_info_set_up_character(
    this: *const PhotographDisposInfo,
    character_id: Option<&Il2CppString>,
    pause_data: *const PhotographPauseData,
    body_acc_data: *const AccessoryData,
    face_acc_data: *const AccessoryData,
    weapon_data: *const ItemData,
    is_random: bool,
    method_info: OptionalMethod,
);

/// SetupWeapon - triggers async weapon model loading
#[skyline::from_offset(0x268d530)]
pub fn dispos_info_setup_weapon(this: *const PhotographDisposInfo, method_info: OptionalMethod);

#[skyline::from_offset(0x268a090)]
pub fn dispos_info_set_is_look_at_camera(this: *const PhotographDisposInfo, value: bool, method_info: OptionalMethod);

// ============================================
// PhotographPauseData Bindings
// ============================================

#[skyline::from_offset(0x2694960)]
pub fn pause_data_get_pause_name(this: *const PhotographPauseData, method_info: OptionalMethod) -> Option<&'static Il2CppString>;
