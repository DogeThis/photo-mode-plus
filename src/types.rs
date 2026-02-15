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
    pub move_speed: f32,
    pub look_speed: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuMode {
    None,
    PhotoCommand,
    LoadPreset,
    SavePreset,
    TimeOfDay,
    CameraControl,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CameraField {
    PositionX,
    PositionY,
    PositionZ,
    Pitch,
    Yaw,
    Roll,
    FOV,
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
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScenePreset {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    pub camera: CameraState,
    #[serde(default)]
    pub characters: Vec<CharacterState>,
    /// Time of day (0=Morning, 1=Day, 2=Evening, 3=Night)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<i32>,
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