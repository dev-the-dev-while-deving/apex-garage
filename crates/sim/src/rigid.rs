//! 6-degree-of-freedom rigid body.

use glam::{DMat3, DQuat, DVec3};

/// A rigid body. Position is the centre of gravity; velocities are in the world frame.
#[derive(Clone, Debug, PartialEq)]
pub struct RigidBody {
    pub pos: DVec3,
    pub rot: DQuat,
    pub vel: DVec3,
    pub ang_vel: DVec3,
    pub mass: f64,
    /// Principal moments of inertia about the body x (roll), y (pitch) and z (yaw) axes.
    pub inertia: DVec3,
    force: DVec3,
    torque: DVec3,
}

impl RigidBody {
    pub fn new(mass: f64, inertia: DVec3) -> Self {
        Self {
            pos: DVec3::ZERO,
            rot: DQuat::IDENTITY,
            vel: DVec3::ZERO,
            ang_vel: DVec3::ZERO,
            mass,
            inertia,
            force: DVec3::ZERO,
            torque: DVec3::ZERO,
        }
    }

    /// Body-frame point to world frame.
    pub fn to_world(&self, p: DVec3) -> DVec3 {
        self.pos + self.rot * p
    }

    /// Velocity of a world-frame point fixed to the body.
    pub fn point_velocity(&self, world_point: DVec3) -> DVec3 {
        self.vel + self.ang_vel.cross(world_point - self.pos)
    }

    /// World-frame inertia tensor.
    pub fn inertia_world(&self) -> DMat3 {
        let r = DMat3::from_quat(self.rot);
        r * DMat3::from_diagonal(self.inertia) * r.transpose()
    }

    /// Add a world-frame force at a world-frame point.
    pub fn apply_force_at(&mut self, force: DVec3, world_point: DVec3) {
        self.force += force;
        self.torque += (world_point - self.pos).cross(force);
    }

    pub fn apply_force(&mut self, force: DVec3) {
        self.force += force;
    }

    pub fn apply_torque(&mut self, torque: DVec3) {
        self.torque += torque;
    }

    /// Kinetic energy, translational plus rotational.
    pub fn kinetic_energy(&self) -> f64 {
        0.5 * self.mass * self.vel.length_squared()
            + 0.5 * self.ang_vel.dot(self.inertia_world() * self.ang_vel)
    }

    /// Semi-implicit Euler step, then clear accumulated forces.
    pub fn integrate(&mut self, dt: f64) {
        self.vel += self.force / self.mass * dt;
        let iw = self.inertia_world();
        let gyro = self.ang_vel.cross(iw * self.ang_vel);
        self.ang_vel += iw.inverse() * (self.torque - gyro) * dt;
        self.pos += self.vel * dt;
        let w = self.ang_vel;
        let dq = DQuat::from_xyzw(w.x, w.y, w.z, 0.0) * self.rot;
        self.rot = DQuat::from_xyzw(
            self.rot.x + 0.5 * dt * dq.x,
            self.rot.y + 0.5 * dt * dq.y,
            self.rot.z + 0.5 * dt * dq.z,
            self.rot.w + 0.5 * dt * dq.w,
        )
        .normalize();
        self.force = DVec3::ZERO;
        self.torque = DVec3::ZERO;
    }
}
