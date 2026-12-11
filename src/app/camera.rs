//! Orbit camera. The world is Z up.

use eframe::egui::{Pos2, Rect, Vec2};
use glam::camera::rh::{proj::opengl, view};
use glam::{Mat4, Vec3, Vec4};

const FOV: f32 = 0.75;
const MAX_PITCH: f32 = 1.5690;

#[derive(Clone, Copy)]
pub enum View {
    Front,
    Back,
    Right,
    Left,
    Top,
    Iso,
}

pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub orthographic: bool,
}

impl Default for Camera {
    fn default() -> Self {
        let mut camera = Self {
            target: Vec3::new(0.0, 0.0, 12.0),
            yaw: 0.0,
            pitch: 0.0,
            distance: 95.0,
            orthographic: false,
        };
        camera.set_view(View::Iso);
        camera
    }
}

impl Camera {
    pub fn set_view(&mut self, v: View) {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        (self.yaw, self.pitch) = match v {
            View::Front => (-FRAC_PI_2, 0.0),
            View::Back => (FRAC_PI_2, 0.0),
            View::Right => (0.0, 0.0),
            View::Left => (PI, 0.0),
            View::Top => (-FRAC_PI_2, MAX_PITCH),
            View::Iso => (-FRAC_PI_2 + FRAC_PI_4, 0.6),
        };
    }

    /// Unit vector from the target towards the camera.
    fn back(&self) -> Vec3 {
        Vec3::new(
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
        )
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let eye = self.target + self.back() * self.distance;
        let view = view::look_at_mat4(eye, self.target, Vec3::Z);
        let projection = if self.orthographic {
            let h = self.distance * (FOV * 0.5).tan();
            let w = h * aspect;
            opengl::orthographic(-w, w, -h, h, -4000.0, self.distance + 4000.0)
        } else {
            let near = (self.distance * 0.01).clamp(0.2, 20.0);
            opengl::perspective(FOV, aspect, near, self.distance * 4.0 + 4000.0)
        };
        projection * view
    }

    /// World space ray under a screen position: `(origin, unit direction)`.
    pub fn ray(&self, pos: Pos2, rect: Rect) -> (Vec3, Vec3) {
        let x = (pos.x - rect.left()) / rect.width() * 2.0 - 1.0;
        let y = 1.0 - (pos.y - rect.top()) / rect.height() * 2.0;
        let inverse = self.view_projection(rect.width() / rect.height()).inverse();
        let unproject = |z: f32| {
            let p = inverse * Vec4::new(x, y, z, 1.0);
            p.truncate() / p.w
        };
        let near = unproject(-1.0);
        // A point part way into the volume keeps precision with a distant far plane.
        let further = unproject(0.5);
        (near, (further - near).normalize_or_zero())
    }

    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw -= delta.x * 0.008;
        self.pitch = (self.pitch + delta.y * 0.008).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Drags the scene so that it follows the pointer.
    pub fn pan(&mut self, delta: Vec2, viewport_height: f32) {
        let forward = -self.back();
        let right = forward.cross(Vec3::Z).normalize_or_zero();
        let up = right.cross(forward);
        let per_pixel = 2.0 * self.distance * (FOV * 0.5).tan() / viewport_height.max(1.0);
        self.target += (up * delta.y - right * delta.x) * per_pixel;
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.0018).exp()).clamp(3.0, 6000.0);
    }

    /// Centres the box and backs away until it fits.
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        self.target = (min + max) * 0.5;
        let radius = (max - min).length() * 0.5;
        self.distance = (radius / (FOV * 0.5).sin()).clamp(10.0, 6000.0);
    }
}
