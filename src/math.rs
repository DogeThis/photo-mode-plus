use crate::types::Vector3;

pub fn euler_to_forward(euler: &Vector3) -> Vector3 {
    let pitch = euler.x.to_radians();
    let yaw = euler.y.to_radians();
    Vector3 { 
        x: yaw.sin() * pitch.cos(), 
        y: -pitch.sin(), 
        z: yaw.cos() * pitch.cos() 
    }
}

pub fn euler_to_right(euler: &Vector3) -> Vector3 {
    let yaw = (euler.y + 90.0).to_radians();
    Vector3 { 
        x: yaw.sin(), 
        y: 0.0, 
        z: yaw.cos() 
    }
}

pub fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if value < min { min } else if value > max { max } else { value }
}

pub fn normalize_angle(angle: f32) -> f32 {
    let mut a = angle % 360.0;
    if a > 180.0 { a -= 360.0; }
    if a < -180.0 { a += 360.0; }
    a
}

