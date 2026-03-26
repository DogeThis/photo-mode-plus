use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct Vector3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vector3 {
    pub const ZERO: Vector3 = Vector3 { x: 0.0, y: 0.0, z: 0.0 };
}

#[derive(Clone, Copy, Debug)]
pub struct FreeCamState {
    pub position: Vector3,
    pub euler: Vector3,      // pitch (x), yaw (y), roll (z)
    pub fov: f32,
}

impl FreeCamState {
    /// Get a camera field value by menu index (2=PosX, 3=PosY, 4=PosZ, 5=Pitch, 6=Yaw, 7=Roll, 8=FOV).
    pub fn get_field(&self, index: i32) -> Option<f32> {
        match index {
            2 => Some(self.position.x),
            3 => Some(self.position.y),
            4 => Some(self.position.z),
            5 => Some(self.euler.x),
            6 => Some(self.euler.y),
            7 => Some(self.euler.z),
            8 => Some(self.fov),
            _ => None,
        }
    }

    /// Set a camera field value by menu index.
    pub fn set_field(&mut self, index: i32, value: f32) {
        match index {
            2 => self.position.x = value,
            3 => self.position.y = value,
            4 => self.position.z = value,
            5 => self.euler.x = value,
            6 => self.euler.y = value,
            7 => self.euler.z = value,
            8 => self.fov = value,
            _ => {}
        }
    }
}

impl From<&CameraState> for FreeCamState {
    fn from(cam: &CameraState) -> Self {
        FreeCamState {
            position: Vector3 { x: cam.position[0], y: cam.position[1], z: cam.position[2] },
            euler: Vector3 { x: cam.euler[0], y: cam.euler[1], z: cam.euler[2] },
            fov: cam.fov,
        }
    }
}

impl From<&FreeCamState> for CameraState {
    fn from(cam: &FreeCamState) -> Self {
        CameraState {
            position: [cam.position.x, cam.position.y, cam.position.z],
            euler: [cam.euler.x, cam.euler.y, cam.euler.z],
            fov: cam.fov,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuMode {
    None,
    PhotoCommand,
    CameraControl,
    CharacterControl,
    LightControl,
    Teleport,
    Expression,
    // Somniel-specific submenus
    LoadPreset,
    SavePreset,
    TimeOfDay,
    // Kizuna-specific submenus
    SpotList,
    SceneList,
    Locator,
}

/// Clamping limits for character fields.
pub const CHAR_POS_MIN: f32 = -9999.0;
pub const CHAR_POS_MAX: f32 = 9999.0;
pub const CHAR_ROT_MIN: f32 = 0.0;
pub const CHAR_ROT_MAX: f32 = 360.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CharacterField {
    PositionX,
    PositionY,
    PositionZ,
    RotationY,
}

impl CharacterField {
    /// Valid range for this field.
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::PositionX | Self::PositionY | Self::PositionZ => (CHAR_POS_MIN, CHAR_POS_MAX),
            Self::RotationY => (CHAR_ROT_MIN, CHAR_ROT_MAX),
        }
    }

    /// Localized field name for the keyboard header.
    fn label(self) -> String {
        match self {
            Self::PositionX => format!("{} X", engage::mess::Mess::get("MID_PFC_CHR_POS")),
            Self::PositionY => format!("{} Y", engage::mess::Mess::get("MID_PFC_CHR_POS")),
            Self::PositionZ => format!("{} Z", engage::mess::Mess::get("MID_PFC_CHR_POS")),
            Self::RotationY => engage::mess::Mess::get("MID_PFC_CHR_ROT").to_string(),
        }
    }

    /// Format the keyboard header: "Field Name (Range: min ~ max)"
    pub fn keyboard_header(self) -> &'static unity::prelude::Il2CppString {
        let (min, max) = self.range();
        let range = engage::mess::Mess::get("MID_PFC_KB_HINT_RANGE");
        format!("{} ({range}: {min} ~ {max})", self.label()).into()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LookAtTarget {
    Camera,          // Vanilla: Y-flattened target, 80° angle limit
    CameraPlus,      // No Y-flattening (allows vertical tilt), 80° angle limit
    Free,
    Character(usize),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CameraState {
    pub position: [f32; 3],
    pub euler: [f32; 3],
    pub fov: f32,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CharacterState {
    pub slot: u8,
    pub character_id: String,
    pub pose_name: String,
    pub pose_frame: i32,
    pub face_anime: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_accessory_aid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_accessory_aid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon_iid: Option<String>,
    #[serde(default = "default_true")]
    pub look_at_camera: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    pub rotation_y: Option<f32>,
    /// Look-at target: None = camera, "free" = no gaze, "char:N" = look at slot N
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    pub look_at_target: Option<String>,
    /// Whether foot IK grounding is enabled for this character
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    pub grounding: Option<bool>,
    /// Custom expression override index (into FACE_ANIME_NAMES)
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    pub expression_override: Option<usize>,
}

impl Default for CharacterState {
    fn default() -> Self {
        Self {
            slot: 0,
            character_id: String::new(),
            pose_name: String::new(),
            pose_frame: 0,
            face_anime: String::new(),
            body_accessory_aid: None,
            face_accessory_aid: None,
            weapon_iid: None,
            look_at_camera: true,
            position: None,
            rotation_y: None,
            look_at_target: None,
            grounding: None,
            expression_override: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScenePreset {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// Time of day (0=Morning, 1=Day, 2=Evening, 3=Night)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<i32>,
    /// Light direction euler angles [pitch, yaw, roll]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_euler: Option<[f32; 3]>,
    pub camera: CameraState,
    #[serde(default)]
    pub characters: Vec<CharacterState>,
}

impl ScenePreset {
    pub fn has_characters(&self) -> bool {
        !self.characters.is_empty()
    }
}

fn default_version() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScenePresetFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub zones: HashMap<String, Vec<ScenePreset>>,
}

impl Default for ScenePresetFile {
    fn default() -> Self {
        Self {
            version: 1,
            zones: HashMap::new(),
        }
    }
}

// ============================================
// Photo Spot Types (template: camera + slot positions, no character assignments)
// ============================================

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PhotoSpot {
    pub name: String,
    pub camera: CameraState,
    #[serde(default)]
    pub slots: Vec<SpotSlot>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpotSlot {
    pub index: u8,
    #[serde(default)]
    pub slot_type: SpotSlotType,
    pub position: [f32; 3],
    pub rotation_y: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SpotSlotType {
    #[default]
    Human,
    Mascot,
}

