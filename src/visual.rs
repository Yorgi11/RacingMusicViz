use macroquad::prelude::*;
use racing_music_viz::Features;
use serde::Deserialize;
use std::cell::{Cell, RefCell};

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Mapping {
    pub bass_gain: f32,
    pub high_gain: f32,
    pub pulse_gain: f32,
    pub smoothing: f32,
    pub motion: f32,
    pub flash: f32,
    pub speed: f32,
    pub bar_reactivity: f32,
    pub background_reactivity: f32,
    pub bloom_strength: f32,
    pub laser_intensity: f32,
}
impl Default for Mapping {
    fn default() -> Self {
        Self {
            bass_gain: 0.65,
            high_gain: 0.65,
            pulse_gain: 0.7,
            smoothing: 9.0,
            motion: 1.0,
            flash: 0.5,
            speed: 1.0,
            bar_reactivity: 2.3,
            background_reactivity: 1.0,
            bloom_strength: 1.75,
            laser_intensity: 1.25,
        }
    }
}
impl Mapping {
    pub fn load() -> Self {
        std::fs::read_to_string("mapping.toml")
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }
}
#[derive(Clone, Copy)]
struct CannonBurst {
    time: f32,
    world_segment: i32,
    strength: f32,
}

#[derive(Default)]
pub struct Visual {
    bass: f32,
    high: f32,
    mid: f32,
    combined: f32,
    major: f32,
    pulse: f32,
    last_event: f64,
    laser_events: u64,
    bpm: f32,
    beat_confidence: f32,
    beat_offset: f32,
    post: RefCell<Option<PostProcess>>,
    title: String,
    duration: f32,
    motion_distance: Cell<f32>,
    last_motion_time: Cell<Option<f32>>,
    cannon_burst: Option<CannonBurst>,
    cannon_baseline: f32,
    cannon_previous_onset: Option<f64>,
    cannon_onset_interval: f32,
    cannon_previous_time: Option<f64>,
}
// The stable world index preserves module identity as the camera crosses a segment boundary.
fn segment(travel: f32, slot: i32, spacing: f32) -> (i32, f32) {
    let base = (travel / spacing).floor() as i32;
    (
        base + slot,
        -(slot as f32 * spacing - travel.rem_euclid(spacing) + 2.0),
    )
}
fn influence(distance: f32) -> f32 {
    let distance = distance.max(0.0);
    let width = if distance < 20.79 { 7.0 } else { 19.0 };
    let d = (distance - 20.79) / width;
    (-d * d).exp()
}
fn bar_height(reactive: f32) -> f32 {
    let compressed = (1.0 + reactive.max(0.0) * 2.0 * 1.2).ln();
    1.1 * (0.23 + 11.5 * compressed / (1.0 + compressed))
}
fn color(r: f32, g: f32, b: f32) -> Color {
    Color::new(r, g, b, 1.0)
}
// Closed box with outward-facing triangles and explicit per-face normals.
fn fill_cube_mesh(mesh: &mut Mesh, p: Vec3, s: Vec3, c: Color) {
    let h = s * 0.5;
    let faces: [(Vec3, [Vec3; 4]); 6] = [
        (
            vec3(0., 0., 1.),
            [
                vec3(-h.x, -h.y, h.z),
                vec3(h.x, -h.y, h.z),
                vec3(h.x, h.y, h.z),
                vec3(-h.x, h.y, h.z),
            ],
        ),
        (
            vec3(0., 0., -1.),
            [
                vec3(h.x, -h.y, -h.z),
                vec3(-h.x, -h.y, -h.z),
                vec3(-h.x, h.y, -h.z),
                vec3(h.x, h.y, -h.z),
            ],
        ),
        (
            vec3(1., 0., 0.),
            [
                vec3(h.x, -h.y, h.z),
                vec3(h.x, -h.y, -h.z),
                vec3(h.x, h.y, -h.z),
                vec3(h.x, h.y, h.z),
            ],
        ),
        (
            vec3(-1., 0., 0.),
            [
                vec3(-h.x, -h.y, -h.z),
                vec3(-h.x, -h.y, h.z),
                vec3(-h.x, h.y, h.z),
                vec3(-h.x, h.y, -h.z),
            ],
        ),
        (
            vec3(0., 1., 0.),
            [
                vec3(-h.x, h.y, h.z),
                vec3(h.x, h.y, h.z),
                vec3(h.x, h.y, -h.z),
                vec3(-h.x, h.y, -h.z),
            ],
        ),
        (
            vec3(0., -1., 0.),
            [
                vec3(-h.x, -h.y, -h.z),
                vec3(h.x, -h.y, -h.z),
                vec3(h.x, -h.y, h.z),
                vec3(-h.x, -h.y, h.z),
            ],
        ),
    ];
    let vertices = &mut mesh.vertices;
    let indices = &mut mesh.indices;
    vertices.clear();
    indices.clear();
    for (normal, corners) in faces {
        let base = vertices.len() as u16;
        for corner in corners {
            let mut vertex = Vertex::new2(p + corner, vec2(0.0, 0.0), c);
            vertex.normal = normal.extend(0.0);
            vertices.push(vertex);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}
#[cfg(test)]
fn cube_mesh(p: Vec3, s: Vec3, c: Color) -> Mesh {
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(24),
        indices: Vec::with_capacity(36),
        texture: None,
    };
    fill_cube_mesh(&mut mesh, p, s, c);
    mesh
}
thread_local! {
    static CUBE_MESH: RefCell<Mesh> = RefCell::new(Mesh { vertices: Vec::with_capacity(24), indices: Vec::with_capacity(36), texture: None });
}
fn cube(p: Vec3, s: Vec3, c: Color) {
    CUBE_MESH.with(|mesh| {
        let mut mesh = mesh.borrow_mut();
        fill_cube_mesh(&mut mesh, p, s, c);
        draw_mesh(&mesh);
    });
}
impl Visual {
    pub fn cannon_event_time(&self) -> Option<f32> {
        self.cannon_burst.map(|burst| burst.time)
    }
    pub fn set_track(&mut self, title: &str, duration: f32) {
        self.title = title.to_owned();
        self.duration = duration.max(0.0);
        self.last_motion_time.set(None);
        self.laser_events = 0;
        self.last_event = -1.0;
        self.cannon_burst = None;
        self.cannon_baseline = 0.0;
        self.cannon_previous_onset = None;
        self.cannon_onset_interval = 0.0;
        self.cannon_previous_time = None;
    }
    pub fn set_beat(&mut self, bpm: f32, confidence: f32, offset: f32) {
        self.bpm = bpm.max(0.0);
        self.beat_confidence = confidence.clamp(0.0, 1.0);
        self.beat_offset = offset;
    }
    pub fn update(&mut self, f: &Features, dt: f32, c: &Mapping) {
        // Analysis timestamps follow the playback clock, so effects freeze while paused.
        // Reset the event history on seeks rather than carrying a burst across a jump.
        if let Some(previous) = self.cannon_previous_time {
            if f.timestamp < previous - 0.25 || f.timestamp > previous + 0.5 {
                self.cannon_burst = None;
                self.cannon_previous_onset = None;
                self.cannon_onset_interval = 0.0;
                self.cannon_baseline = f.loudness;
            }
        }
        self.cannon_previous_time = Some(f.timestamp);
        let baseline = self.cannon_baseline;
        self.cannon_baseline += (f.loudness - self.cannon_baseline) * (1.0 - (-dt * 0.65).exp());
        if f.transient && f.timestamp != self.last_event {
            let interval = self
                .cannon_previous_onset
                .map(|last| (f.timestamp - last) as f32);
            let rhythm_change = interval
                .map(|gap| {
                    self.cannon_onset_interval > 0.0
                        && gap > 0.08
                        && gap < 2.0
                        && (gap - self.cannon_onset_interval).abs()
                            > self.cannon_onset_interval * 0.35
                })
                .unwrap_or(false);
            if let Some(gap) = interval.filter(|gap| *gap > 0.08 && *gap < 2.0) {
                self.cannon_onset_interval = if self.cannon_onset_interval == 0.0 {
                    gap
                } else {
                    self.cannon_onset_interval * 0.8 + gap * 0.2
                };
            }
            self.cannon_previous_onset = Some(f.timestamp);
            let significant = f.loudness > 0.85
                && (f.loudness > baseline + 0.18 || f.loudness > 1.12 || rhythm_change);
            let ready = self
                .cannon_burst
                .map(|burst| f.timestamp - burst.time as f64 > 2.5)
                .unwrap_or(true);
            if significant && ready && c.flash > 0.0 && c.background_reactivity > 0.0 {
                let world_segment = ((self.motion_distance.get() + 33.0) / 28.0).round() as i32 * 4;
                self.cannon_burst = Some(CannonBurst {
                    time: f.timestamp as f32,
                    world_segment,
                    strength: f.loudness.clamp(0.55, 1.3),
                });
            }
        }
        let k = 1.0 - (-dt * (c.smoothing.max(0.1) * 1.8)).exp();
        self.bass += (((f.bands[0] + f.bands[1]) * c.bass_gain).max(0.0) - self.bass) * k;
        self.high += (((f.bands[4] + f.bands[5]) * c.high_gain).max(0.0) - self.high) * k;
        self.mid += (((f.bands[2] + f.bands[3]) * 0.65).clamp(0., 1.) - self.mid) * k;
        let bass = self.bass / (1.0 + self.bass);
        let high = self.high / (1.0 + self.high);
        let response = (bass * 0.45 + self.mid * 0.30 + high * 0.25).clamp(0.0, 1.0);
        self.combined = response;
        let sustained = ((f.loudness - 0.81648) / 0.5).clamp(0.0, 1.0);
        let strong_transient = if f.transient && f.loudness > 0.81648 {
            0.9
        } else {
            0.0
        };
        let target = sustained.max(strong_transient);
        let rate = if target > self.major { 12.0 } else { 3.0 };
        self.major += (target - self.major) * (1.0 - (-dt * rate).exp());
        self.pulse = (self.pulse - dt * 3.).max(0.);
        if f.transient && f.timestamp != self.last_event {
            self.last_event = f.timestamp;
            self.laser_events = self.laser_events.wrapping_add(1);
            self.pulse = 1.;
        }
    }
    pub fn draw(&self, mode: usize, time: f32, c: &Mapping, intensity: f32, palette: usize) {
        let bass = ((self.bass * intensity) / (1.0 + self.bass * intensity)).clamp(0., 1.);
        let high = ((self.high * intensity) / (1.0 + self.high * intensity)).clamp(0., 1.);
        let mid = (self.mid * intensity).clamp(0., 1.);

        let major = (self.major * intensity).clamp(0., 1.);
        let pulse = (self.pulse * c.flash * c.pulse_gain * intensity).clamp(0., 1.);
        let combined = (self.combined * intensity + pulse * 0.2).clamp(0., 1.);
        let (cyan, pink) = if palette % 2 == 0 {
            (
                color(0.02, 0.5 + 0.35 * bass, 0.9),
                color(0.8, 0.025, 0.35 + 0.35 * high),
            )
        } else {
            (color(0.36, 0.14, 0.9), color(0.95, 0.32, 0.04))
        };
        let width = screen_width().max(1.0) as u32;
        let height = screen_height().max(1.0) as u32;
        let mut post = self.post.borrow_mut();
        if post.as_ref().map(|p| p.size) != Some((width, height)) {
            *post = Some(PostProcess::new(width, height));
        }
        let post = post.as_ref().unwrap();
        if mode == 0 {
            self.render_sign(&post.sign, &post.sign_font, time);
        }
        let travel = match self.last_motion_time.get() {
            None => time.max(0.0) * c.speed.max(0.0) * 14.0,
            Some(previous) => {
                let delta = time - previous;
                if (0.0..=0.5).contains(&delta) {
                    self.motion_distance.get() + delta * c.speed.max(0.0) * 14.0
                } else {
                    self.motion_distance.get()
                }
            }
        };
        self.motion_distance.set(travel);
        self.last_motion_time.set(Some(time));
        // Keep the view centered so mirrored projectors remain symmetric on screen.
        let sway = 0.0;
        // The sky is rendered behind the 3D world into the same multisampled target.
        set_camera(&Camera2D {
            render_target: Some(post.target.clone()),
            ..Camera2D::from_display_rect(Rect::new(0.0, 0.0, width as f32, height as f32))
        });
        clear_background(BLACK);
        post.sky.set_uniform("SkyTime", time * c.motion.max(0.0));
        post.sky.set_uniform("SkyEnergy", combined);
        post.sky.set_uniform("SkyPulse", pulse);
        post.sky
            .set_uniform("SkyResolution", vec2(width as f32, height as f32));
        gl_use_material(&post.sky);
        draw_rectangle(0.0, 0.0, width as f32, height as f32, WHITE);
        gl_use_default_material();
        set_camera(&Camera3D {
            render_target: Some(post.target.clone()),
            position: vec3(sway, 2.4, 0.),
            target: vec3(sway * 0.2, 2.0, -32.),
            up: vec3(0.0, 1.0, 0.0),
            fovy: 60.0_f32.to_radians(),
            z_near: 0.1,
            z_far: 240.,
            ..Default::default()
        });
        // Camera switch flushes and resolves the sign render target before mip generation.
        if mode == 0 {
            unsafe {
                get_internal_gl()
                    .quad_context
                    .texture_generate_mipmaps(post.sign.texture.raw_miniquad_id());
            }
        }

        match mode {
            0 => self.highway(
                travel,
                bass,
                mid,
                combined,
                major,
                high,
                pulse,
                cyan,
                pink,
                c,
                &post.lighting,
                &post.sign.texture,
                &post.laser,
                &post.laser_texture,
                &post.fire,
                &post.smoke,
                time,
                intensity,
            ),
            1 => self.tunnel(travel, bass, high, pulse, cyan, pink),
            _ => self.space(travel, bass, high, pulse, cyan, pink),
        }
        set_default_camera();
        unsafe {
            get_internal_gl()
                .quad_context
                .texture_generate_mipmaps(post.target.texture.raw_miniquad_id());
        }
        // Bright-pass downsample followed by horizontal and vertical Gaussian blur.
        let bw = post.bloom_a.texture.width();
        let bh = post.bloom_a.texture.height();
        set_camera(&Camera2D {
            render_target: Some(post.bloom_a.clone()),
            ..Camera2D::from_display_rect(Rect::new(0.0, 0.0, bw, bh))
        });
        clear_background(BLACK);
        post.blur
            .set_uniform("Direction", vec2(2.0 / width as f32, 0.0));
        post.blur.set_uniform("Threshold", 0.45f32);
        gl_use_material(&post.blur);
        draw_texture_ex(
            &post.target.texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(bw, bh)),
                flip_y: true,
                ..Default::default()
            },
        );
        gl_use_default_material();
        set_camera(&Camera2D {
            render_target: Some(post.bloom_b.clone()),
            ..Camera2D::from_display_rect(Rect::new(0.0, 0.0, bw, bh))
        });
        clear_background(BLACK);
        post.blur.set_uniform("Direction", vec2(0.0, 1.0 / bh));
        post.blur.set_uniform("Threshold", -1.0f32);
        gl_use_material(&post.blur);
        draw_texture_ex(
            &post.bloom_a.texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(bw, bh)),
                flip_y: true,
                ..Default::default()
            },
        );
        gl_use_default_material();
        set_default_camera();
        let activation = (bass * 0.5 + mid * 0.25 + high * 0.25 + pulse * 0.25).clamp(0.0, 1.0);
        post.material.set_uniform(
            "Bloom",
            (0.2 + activation * activation) * c.bloom_strength.max(0.0) * c.flash.clamp(0.0, 1.0),
        );
        post.material
            .set_uniform("Texel", vec2(1.0 / width as f32, 1.0 / height as f32));
        post.material
            .set_texture("BloomTex", post.bloom_b.texture.clone());
        gl_use_material(&post.material);
        draw_texture_ex(
            &post.target.texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(width as f32, height as f32)),
                flip_y: true,
                ..Default::default()
            },
        );
        gl_use_default_material();
    }
    fn highway(
        &self,
        travel: f32,
        bass: f32,
        mid: f32,
        combined: f32,
        major: f32,
        high: f32,
        pulse: f32,
        cyan: Color,
        pink: Color,
        mapping: &Mapping,
        lighting: &Material,
        sign: &Texture2D,
        laser_material: &Material,
        laser_texture: &Texture2D,
        fire_material: &Material,
        smoke_material: &Material,
        audio_time: f32,
        intensity: f32,
    ) {
        let camera = vec3(0.0, 2.4, 0.0);
        let lasers = self.city_lasers(audio_time, travel, combined, high, pulse, mapping);
        laser_material.set_uniform("CameraSphere", vec4(camera.x, camera.y, camera.z, 5.0));
        lighting.set_uniform("CameraSphere", vec4(camera.x, camera.y, camera.z, 5.0));
        let fire = self
            .cannon_burst
            .and_then(|burst| {
                let age = audio_time - burst.time;
                let z = -(burst.world_segment as f32 * 7.0 - travel + 2.0);
                if (0.0..0.7).contains(&age)
                    && z < -5.0
                    && z > -150.0
                    && intensity > 0.0
                    && mapping.flash > 0.0
                {
                    let envelope = (age / 0.10).min(1.0) * ((0.7 - age) / 0.3).min(1.0);
                    let flicker = 0.82 + 0.18 * (age * 31.0).sin();
                    Some(vec4(
                        0.0,
                        2.2,
                        z,
                        envelope
                            * flicker
                            * burst.strength
                            * intensity
                            * mapping.background_reactivity.max(0.0),
                    ))
                } else {
                    None
                }
            })
            .unwrap_or(Vec4::ZERO);
        lighting.set_uniform("FireLight", fire);
        let mut impacts: Vec<&LaserBeam> = lasers
            .iter()
            .filter(|beam| {
                beam.hit
                    && beam.end.z <= 10.0
                    && beam.end.z >= -200.0
                    && beam.end.distance(camera) >= 5.0
            })
            .collect();
        impacts.sort_by(|a, b| a.end.z.abs().total_cmp(&b.end.z.abs()));
        for index in 0..8 {
            let hit = impacts.get(index).copied();
            let point = hit
                .map(|beam| {
                    let p = beam.end - (beam.end - beam.start).normalize_or_zero() * 0.5;
                    vec4(p.x, p.y, p.z, beam.strength)
                })
                .unwrap_or(Vec4::ZERO);
            let tint = hit
                .map(|beam| vec4(beam.tint.r, beam.tint.g, beam.tint.b, 1.0))
                .unwrap_or(Vec4::ZERO);
            lighting.set_uniform(&format!("Hit{}", index), point);
            lighting.set_uniform(&format!("HitColor{}", index), tint);
        }
        // World-space shader evaluates smooth bar illumination per pixel.
        // Keep the shader phase small: mediump precision loses position as travel grows.
        lighting.set_uniform("Travel", travel.rem_euclid(7.0));
        lighting.set_uniform("Levels", vec4(combined, combined, pulse, 0.0));
        lighting.set_uniform("LeftLight", vec4(cyan.r, cyan.g, cyan.b, 1.0));
        lighting.set_uniform("RightLight", vec4(pink.r, pink.g, pink.b, 1.0));
        gl_use_material(lighting);
        // The city sits on a continuous surface below the elevated highway.
        // Its extent covers the entire skyline, including the outermost towers.
        cube(
            vec3(0.0, -0.55, -105.0),
            vec3(270.0, 0.5, 270.0),
            color(0.034, 0.043, 0.069),
        );
        for side in [-1.0f32, 1.0] {
            // Parallel service roads and raised pedestrian verges recede into the city.
            cube(
                vec3(side * 30.0, -0.285, -105.0),
                vec3(9.0, 0.035, 250.0),
                color(0.055, 0.066, 0.09),
            );
            cube(
                vec3(side * 25.0, -0.20, -105.0),
                vec3(1.4, 0.20, 250.0),
                color(0.09, 0.11, 0.15),
            );
            cube(
                vec3(side * 35.0, -0.20, -105.0),
                vec3(1.4, 0.20, 250.0),
                color(0.09, 0.11, 0.15),
            );
            cube(
                vec3(side * 10.8, -0.20, -85.0),
                vec3(2.1, 0.20, 190.0),
                color(0.085, 0.105, 0.14),
            );
        }
        cube(
            vec3(0., -0.2, -85.),
            vec3(18., 0.4, 190.),
            color(0.045, 0.055, 0.085),
        );
        cube(
            vec3(0., -0.01, -85.),
            vec3(14., 0.04, 190.),
            color(0.075, 0.09, 0.12),
        );
        gl_use_default_material();
        for side in [-1., 1.] {
            cube(
                vec3(side * 7.4, 0.27, -85.),
                vec3(0.35, 0.55, 190.),
                color(0.07, 0.09, 0.12),
            );
            cube(
                vec3(side * 7.35, 0.57, -85.),
                vec3(0.09, 0.06, 190.),
                if side < 0. { cyan } else { pink },
            );
            cube(
                vec3(side * 9.0, -0.5, -85.),
                vec3(3., 1., 190.),
                color(0.025, 0.03, 0.05),
            );
        }
        // These large accents remain in the far background; their apparent
        // approach is a bounded oscillation, never crossing the foreground.
        if major > 0.025 {
            for side in [-1.0f32, 1.0] {
                for i in 0..7 {
                    let depth =
                        -150.0 + (travel * 0.015 + i as f32 * 0.6).sin() * 12.0 - i as f32 * 4.0;
                    let x = side * (20.0 + i as f32 * 6.0);
                    let height = (3.0 + major * (31.0 + (i % 3) as f32 * 5.0)) * 1.25;
                    let base = if side < 0.0 { cyan } else { pink };
                    let brightness = (major * 2.0).clamp(0.0, 1.0);
                    cube(
                        vec3(x, 7.0 + height * 0.5, depth),
                        vec3(2.2 + major * 1.4, height, 2.0),
                        color(
                            base.r * brightness,
                            base.g * brightness,
                            base.b * brightness,
                        ),
                    );
                }
            }
        }
        gl_use_material(lighting);
        // Layered city silhouettes: stepped towers, windows, crowns and antennae.
        for side in [-1.0f32, 1.0] {
            for i in 0..16 {
                let x = side * (15.0 + i as f32 * 4.5);
                let z = -105.0 - (i % 5) as f32 * 13.0;
                let height = 22.0 + (i * 19 % 31) as f32;
                let width = 4.0 + (i % 3) as f32 * 1.3;
                let facade = if i % 3 == 0 {
                    color(0.055, 0.075, 0.13)
                } else {
                    color(0.035, 0.05, 0.095)
                };
                // Connect each tower to the lower city grade.
                cube(vec3(x, -0.15, z), vec3(width, 0.3, 8.0), facade);
                cube(vec3(x, height * 0.5, z), vec3(width, height, 8.0), facade);
                cube(
                    vec3(x, height + 2.0, z),
                    vec3(width * 0.65, 4.0, 6.0),
                    color(0.05, 0.075, 0.13),
                );
                let accent = if (i + if side < 0.0 { 0 } else { 1 }) % 3 == 0 {
                    color(0.14, 0.48, 0.67)
                } else {
                    color(0.34, 0.10, 0.42)
                };
                cube(
                    vec3(x, height + 4.1, z),
                    vec3(width * 0.68, 0.18, 6.1),
                    accent,
                );
                if i % 2 == 0 {
                    cube(
                        vec3(x, height + 7.0, z),
                        vec3(0.15, 6.0, 0.15),
                        color(0.14, 0.21, 0.30),
                    );
                    cube(vec3(x, height + 10.0, z), vec3(0.35, 0.35, 0.35), accent);
                }
                // Layered facade ribs and irregular neon window groupings.
                for column in [-1.0f32, 1.0] {
                    cube(
                        vec3(x + column * width * 0.38, height * 0.48, z + 4.08),
                        vec3(0.12, height * 0.82, 0.16),
                        color(0.09, 0.16, 0.24),
                    );
                    for row in 0..5 {
                        if (i + row) % 3 != 0 {
                            let y = 4.0 + row as f32 * (height - 8.0) / 5.0;
                            let light = if (row + i) % 2 == 0 {
                                color(0.08, 0.30, 0.44)
                            } else {
                                color(0.25, 0.08, 0.32)
                            };
                            cube(
                                vec3(x + column * width * 0.2, y, z + 4.12),
                                vec3(width * 0.17, 0.45, 0.10),
                                light,
                            );
                        }
                    }
                }
                if i % 3 == 0 {
                    cube(
                        vec3(x, height * 0.62, z + 4.15),
                        vec3(width * 0.85, 2.5, 0.12),
                        color(0.035, 0.09, 0.15),
                    );
                    cube(
                        vec3(x, height * 0.62, z + 4.23),
                        vec3(width * 0.65, 0.15, 0.08),
                        accent,
                    );
                }
                for row in 0..7 {
                    let y = 4.0 + row as f32 * (height - 7.0) / 7.0;
                    let w = if (row + i) % 4 == 0 {
                        width * 0.65
                    } else {
                        width * 0.35
                    };
                    cube(vec3(x, y, z + 4.05), vec3(w, 0.18, 0.12), accent);
                }
            }
        }

        // Smaller infill blocks give the spaces between towers a grounded street scale.
        for side in [-1.0f32, 1.0] {
            for i in 0..13 {
                let x = side * (39.0 + (i % 4) as f32 * 9.0);
                let z = -54.0 - i as f32 * 10.5;
                let h = 4.5 + (i * 7 % 10) as f32;
                cube(
                    vec3(x, h * 0.5 - 0.3, z),
                    vec3(7.5, h, 7.0),
                    color(0.045, 0.060, 0.09),
                );
                cube(
                    vec3(x, h - 0.25, z),
                    vec3(7.6, 0.14, 7.1),
                    color(0.10, 0.14, 0.20),
                );
                for row in 0..3 {
                    cube(
                        vec3(x, 1.1 + row as f32 * 1.1, z + 3.54),
                        vec3(4.4, 0.12, 0.08),
                        if side < 0.0 {
                            color(0.06, 0.23, 0.31)
                        } else {
                            color(0.25, 0.06, 0.19)
                        },
                    );
                }
            }
        }

        // Receding service decks and illuminated facade fins give the skyline
        // smaller architectural landmarks at several distinct depths.
        for side in [-1.0f32, 1.0] {
            for layer in 0..5 {
                let z = -75.0 - layer as f32 * 19.0;
                let x = side * (22.0 + layer as f32 * 2.8);
                let y = 8.0 + (layer % 3) as f32 * 4.0;
                cube(
                    vec3(x, y, z),
                    vec3(11.0, 0.45, 3.2),
                    color(0.045, 0.065, 0.11),
                );
                cube(
                    vec3(x, y + 0.3, z + 1.55),
                    vec3(10.0, 0.08, 0.12),
                    color(0.08, 0.28, 0.38),
                );
                for fin in 0..4 {
                    let fx = x + side * (fin as f32 - 1.5) * 2.4;
                    cube(
                        vec3(fx, y + 1.5, z),
                        vec3(0.16, 2.8, 0.18),
                        color(0.09, 0.13, 0.22),
                    );
                }
            }
        }
        gl_use_default_material();
        // Thin suspended architecture adds depth.
        for layer in 0..4 {
            let z = -100.0 - layer as f32 * 16.0;
            let y = 16.0 + layer as f32 * 3.0;
            let faint = Color::new(0.08, 0.30 + 0.16 * high, 0.44 + 0.20 * high, 1.0);
            draw_line_3d(vec3(-21.0, y, z), vec3(21.0, y, z), faint);
            draw_line_3d(vec3(-21.0, y, z), vec3(-25.0, y + 4.0, z), faint);
            draw_line_3d(vec3(21.0, y, z), vec3(25.0, y + 4.0, z), faint);
        }
        // A bounded field of distant architectural light and drifting particles.
        // The audio clock also drives the drift, so pause and seek stay coherent.
        let bg = mapping.background_reactivity.max(0.0);
        for i in 0..28 {
            let x = (i as f32 - 13.5) * 3.2;
            let z = -76.0 - (i % 3) as f32 * 5.0;
            let signal = if i % 3 == 0 {
                bass
            } else if i % 3 == 1 {
                mid
            } else {
                high
            };
            let height = (signal * bg * (4.0 + (i % 4) as f32 * 1.4)).clamp(0.0, 12.0);
            let c = if i % 2 == 0 {
                color(0.04, 0.15 + signal * 0.5, 0.28 + signal * 0.55)
            } else {
                color(0.16 + signal * 0.6, 0.03, 0.16 + signal * 0.45)
            };
            cube(
                vec3(x, 13.5 + height * 0.5, z),
                vec3(0.45, 0.15 + height, 0.35),
                c,
            );
        }
        for i in 0..64 {
            let phase = i as f32 * 2.399;
            let x = phase.sin() * (9.0 + (i % 7) as f32 * 3.0);
            let y =
                9.0 + (i % 11) as f32 * 1.5 + (phase + travel * 0.035 * mapping.motion).sin() * 1.5;
            let z = -55.0 - (i % 8) as f32 * 6.0;
            let activity = (high * bg).clamp(0.0, 1.0);
            let size = 0.06 + activity * (0.22 + (i % 3) as f32 * 0.08);
            cube(
                vec3(x, y, z),
                vec3(size, size, size),
                color(
                    0.06 + activity * 0.25,
                    0.14 + activity * 0.55,
                    0.25 + activity * 0.65,
                ),
            );
        }
        // Generate modules beyond the camera's far plane before they become visible.
        for i in 0..38 {
            let (world, z) = segment(travel, i, 7.0);
            for x in [-3.5, 0., 3.5] {
                cube(
                    vec3(x, 0.035, z),
                    vec3(0.075, 0.025, 2.8),
                    color(0.18 + 0.2 * bass, 0.25 + 0.25 * bass, 0.34 + 0.2 * bass),
                );
            }
            for side in [-1., 1.] {
                if world.rem_euclid(4) == 0 {
                    // Compact, grounded paired cannon housings alongside the road.
                    cube(
                        vec3(side * 9.7, 0.15, z),
                        vec3(1.0, 0.85, 1.0),
                        color(0.10, 0.12, 0.16),
                    );
                    cube(
                        vec3(side * 9.7, 0.62, z),
                        vec3(0.56, 0.18, 0.56),
                        color(0.22, 0.24, 0.26),
                    );
                }
                // Service-road lane markings and regularly spaced street lamps.
                cube(
                    vec3(side * 30.0, -0.262, z),
                    vec3(0.09, 0.02, 2.6),
                    color(0.19, 0.23, 0.29),
                );
                if world.rem_euclid(3) == 0 {
                    let lamp_x = side * 10.8;
                    cube(
                        vec3(lamp_x, 2.7, z),
                        vec3(0.14, 5.8, 0.14),
                        color(0.15, 0.19, 0.25),
                    );
                    cube(
                        vec3(lamp_x + side * 0.55, 5.55, z),
                        vec3(1.2, 0.12, 0.16),
                        color(0.16, 0.20, 0.27),
                    );
                    cube(
                        vec3(lamp_x + side * 1.0, 5.46, z),
                        vec3(0.44, 0.12, 0.48),
                        color(0.46, 0.57, 0.67),
                    );
                    cube(
                        vec3(side * 25.0, 2.4, z),
                        vec3(0.12, 5.2, 0.12),
                        color(0.13, 0.17, 0.23),
                    );
                    cube(
                        vec3(side * 25.0, 5.05, z),
                        vec3(0.45, 0.15, 0.45),
                        color(0.30, 0.42, 0.52),
                    );
                }
                cube(
                    vec3(side * 7.4, 0.9, z),
                    vec3(0.16, 1.6, 0.16),
                    color(0.08, 0.11, 0.16),
                );
                let source = combined.powf(0.72);
                let proximity = influence(-z);
                let reactive =
                    (source * mapping.bar_reactivity.max(0.0) * (0.15 + 1.6 * proximity)).max(0.0);
                let fade = ((150.0 + z) / 75.0).clamp(0.0, 1.0);
                let fade = fade * fade * (3.0 - 2.0 * fade);
                let reference =
                    bar_height(0.5 * mapping.bar_reactivity.max(0.0) * (0.15 + 1.6 * proximity));
                let height =
                    (reference + 2.0 * (bar_height(reactive) - reference)).max(0.0) * fade * 0.85;
                cube(
                    vec3(side * 7.1, 0.02 + height * 0.5, z),
                    vec3(0.18 + 0.07 * proximity, height, 0.5),
                    {
                        let base = if side < 0.0 { cyan } else { pink };
                        let brightness =
                            ((0.406 + source * 0.621 + pulse * 0.138) * 1.4).clamp(0.0, 1.0);
                        color(
                            base.r * brightness,
                            base.g * brightness,
                            base.b * brightness,
                        )
                    },
                );
                // Midpoint bars amplify deviations from a shared mid-level reference.
                let secondary_z = z - 3.5;
                let secondary_proximity = influence(-secondary_z);
                let secondary_reactive =
                    (source * mapping.bar_reactivity.max(0.0) * (0.15 + 1.6 * secondary_proximity))
                        .max(0.0);
                let secondary_fade = ((150.0 + secondary_z) / 75.0).clamp(0.0, 1.0);
                let secondary_fade = secondary_fade * secondary_fade * (3.0 - 2.0 * secondary_fade);
                let reference_reactive =
                    0.5 * mapping.bar_reactivity.max(0.0) * (0.15 + 1.6 * secondary_proximity);
                let reference_height = bar_height(reference_reactive);
                let secondary_height = (reference_height
                    + 12.0 * (bar_height(secondary_reactive) - reference_height))
                    .max(0.0)
                    * secondary_fade
                    * 0.85;
                let base = if side < 0.0 { cyan } else { pink };
                let brightness = ((0.406 + source * 0.621 + pulse * 0.138) * 1.4).clamp(0.0, 1.0);
                cube(
                    vec3(side * 7.1, 0.02 + secondary_height * 0.5, secondary_z),
                    vec3(
                        (0.18 + 0.07 * secondary_proximity) * 0.5,
                        secondary_height,
                        0.25,
                    ),
                    color(
                        base.r * brightness,
                        base.g * brightness,
                        base.b * brightness,
                    ),
                );
                cube(
                    vec3(side * 7.4, 1.7, z),
                    vec3(0.22, 0.12, 0.3),
                    if side < 0. { cyan } else { pink },
                );
                if world.rem_euclid(2) == 0 {
                    let height = 5.0 + ((world * 17).rem_euclid(9) as f32) * 1.6;
                    gl_use_material(lighting);
                    let x = side * (12.0 + ((world * 11).rem_euclid(5) as f32) * 3.0);
                    cube(
                        vec3(x, height * 0.5 - 0.3, z),
                        vec3(4.8, height, 5.0),
                        color(0.065, 0.085, 0.13),
                    );
                    cube(
                        vec3(x - side * 2.3, height * 0.55, z),
                        vec3(0.08, height * 0.68, 0.12),
                        color(0.035 + high * 0.08, 0.14 + high * 0.3, 0.2 + high * 0.35),
                    );
                    cube(
                        vec3(x, height - 0.26, z),
                        vec3(4.8, 0.08, 5.0),
                        color(0.07, 0.11, 0.17),
                    );
                    gl_use_default_material();
                    // Recessed facade fins and a staggered illuminated crown.
                    for fin in [-1.0f32, 1.0] {
                        cube(
                            vec3(x + fin * 1.75, height * 0.5, z + 2.54),
                            vec3(0.14, height * 0.8, 0.12),
                            color(0.13, 0.19, 0.27),
                        );
                    }
                    if world.rem_euclid(6) == 0 {
                        cube(
                            vec3(x, height + 0.8, z),
                            vec3(2.9, 2.2, 3.0),
                            color(0.045, 0.065, 0.10),
                        );
                        cube(
                            vec3(x, height + 1.95, z + 1.53),
                            vec3(2.9, 0.12, 0.12),
                            if side < 0.0 {
                                color(0.04, 0.38, 0.55)
                            } else {
                                color(0.5, 0.05, 0.26)
                            },
                        );
                    }
                    for row in 0..4 {
                        cube(
                            vec3(x, height * 0.18 + row as f32 * height * 0.17, z + 2.53),
                            vec3(3.4, 0.08, 0.05),
                            color(0.04 + high * 0.08, 0.1 + high * 0.2, 0.15 + high * 0.25),
                        );
                    }
                }
            }
            if world.rem_euclid(16) == 1 {
                gl_use_material(lighting);
                cube(
                    vec3(-8.0, 5.0, z),
                    vec3(0.55, 10., 0.65),
                    color(0.08, 0.1, 0.14),
                );
                cube(
                    vec3(8., 5., z),
                    vec3(0.55, 10., 0.65),
                    color(0.08, 0.1, 0.14),
                );
                cube(
                    vec3(0., 10., z),
                    vec3(16.5, 0.7, 0.65),
                    color(0.08, 0.1, 0.14),
                );
                gl_use_default_material();
                draw_sign(sign, z + 0.39);
            }
        }
        if let Some(burst) = self.cannon_burst {
            let age = audio_time - burst.time;
            if (0.0..2.5).contains(&age) && intensity > 0.0 && mapping.flash > 0.0 {
                let z = -(burst.world_segment as f32 * 7.0 - travel + 2.0);
                if z < -5.0 && z > -150.0 {
                    draw_cannon_burst(
                        z,
                        age,
                        burst.strength * mapping.background_reactivity.max(0.0) * intensity,
                        fire_material,
                        smoke_material,
                    );
                }
            }
        }
        gl_use_material(laser_material);
        // Draw solid beam cores before translucent spotlight cones. The backend
        // requires depth writes for depth testing, so cones are submitted last.
        for beam in &lasers {
            laser_ribbon(
                beam.start,
                beam.end,
                beam.tint,
                beam.strength,
                laser_texture,
            );
            if beam.hit && beam.end.distance(camera) >= 5.0 {
                draw_sphere(
                    beam.end,
                    0.22,
                    None,
                    Color::new(beam.tint.r, beam.tint.g, beam.tint.b, beam.strength),
                );
            }
        }
        for (index, beam) in lasers.iter().enumerate() {
            if index % 7 == 0 {
                spotlight_cone(beam.start, beam.end, beam.tint, beam.strength);
            }
        }
        gl_use_default_material();
    }
    fn tunnel(&self, travel: f32, bass: f32, _high: f32, pulse: f32, cyan: Color, pink: Color) {
        cube(
            vec3(0., -1.0, -80.),
            vec3(20., 0.5, 180.),
            color(0.035, 0.045, 0.07),
        );
        for i in 0..28 {
            let (world, z) = segment(travel, i, 7.0);
            let c = if world.rem_euclid(2) == 0 { cyan } else { pink };
            let w = 8.0 + bass * 0.6;
            for side in [-1., 1.] {
                cube(
                    vec3(side * w, 5., z),
                    vec3(0.65, 12., 0.8),
                    color(0.08, 0.1, 0.15),
                );
                cube(
                    vec3(side * (w - 0.37), 5., z + 0.42),
                    vec3(0.08, 10., 0.06),
                    c,
                );
            }
            cube(
                vec3(0., 11., z),
                vec3(w * 2., 0.65, 0.8),
                color(0.08, 0.1, 0.15),
            );
            cube(
                vec3(0., 10.62, z + 0.42),
                vec3(w * 2., 0.08 + 0.1 * pulse, 0.06),
                c,
            );
        }
    }
    fn space(&self, travel: f32, bass: f32, high: f32, pulse: f32, cyan: Color, pink: Color) {
        for i in 0..90 {
            let (world, depth) = segment(travel, i, 3.0);
            let angle = world as f32 * 2.399;

            let radius = 4. + world.rem_euclid(7) as f32 * 1.6 + bass * 2.;
            let p = vec3(angle.cos() * radius, 4. + angle.sin() * radius * 0.6, depth);
            let size = 0.08
                + high * 0.12
                + if world.rem_euclid(9) == 0 {
                    0.3 + pulse * 0.3
                } else {
                    0.
                };
            cube(
                p,
                vec3(size, size, size),
                if world.rem_euclid(3) == 0 { pink } else { cyan },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cannon_requires_significant_onset_and_resets_on_seek() {
        let mut visual = Visual::default();
        let mapping = Mapping::default();
        let mut feature = Features {
            timestamp: 1.0,
            loudness: 0.2,
            transient: true,
            ..Default::default()
        };
        visual.update(&feature, 1.0 / 60.0, &mapping);
        assert!(visual.cannon_burst.is_none());
        feature.timestamp = 1.2;
        feature.loudness = 1.2;
        visual.update(&feature, 1.0 / 60.0, &mapping);
        assert_eq!(visual.cannon_event_time(), Some(1.2));
        feature.timestamp = 1.4;
        visual.update(&feature, 1.0 / 60.0, &mapping);
        assert_eq!(visual.cannon_event_time(), Some(1.2));
        feature.timestamp = 0.0;
        feature.transient = false;
        visual.update(&feature, 1.0 / 60.0, &mapping);
        assert!(visual.cannon_burst.is_none());
    }
    #[test]
    fn building_box_faces_are_closed_and_outward() {
        use std::collections::HashMap;
        let mesh = cube_mesh(Vec3::ZERO, vec3(2.0, 4.0, 6.0), WHITE);
        assert_eq!(mesh.indices.len(), 36);
        let mut edges: HashMap<([i32; 3], [i32; 3]), usize> = HashMap::new();
        for tri in mesh.indices.chunks_exact(3) {
            let a = &mesh.vertices[tri[0] as usize];
            let b = &mesh.vertices[tri[1] as usize];
            let c = &mesh.vertices[tri[2] as usize];
            assert!(
                (b.position - a.position)
                    .cross(c.position - a.position)
                    .dot(a.normal.truncate())
                    > 0.0
            );
            let points =
                [a.position, b.position, c.position].map(|p| [p.x as i32, p.y as i32, p.z as i32]);
            for (mut x, mut y) in [
                (points[0], points[1]),
                (points[1], points[2]),
                (points[2], points[0]),
            ] {
                if x > y {
                    std::mem::swap(&mut x, &mut y)
                }
                *edges.entry((x, y)).or_default() += 1;
            }
        }
        assert!(edges.values().all(|&count| count == 2));
    }
    #[test]
    fn laser_stops_at_nearest_building() {
        let blockers = [
            Collider {
                center: vec3(0.0, 2.0, -10.0),
                half: vec3(2.0, 2.0, 1.0),
            },
            Collider {
                center: vec3(0.0, 2.0, -20.0),
                half: vec3(2.0, 2.0, 1.0),
            },
        ];
        let (end, hit) = clip_laser(vec3(0.0, 2.0, 0.0), vec3(0.0, 0.0, -1.0), &blockers);
        assert!(hit);
        assert!((end.z + 9.0).abs() < 1e-4);
    }
    #[test]
    fn segment_identity_and_position_are_continuous_at_wrap() {
        for boundary in 1..20 {
            let t = boundary as f32 * 7.0;
            let (before_id, before_z) = segment(t - 0.001, 1, 7.0);
            let (after_id, after_z) = segment(t + 0.001, 0, 7.0);
            assert_eq!(before_id, after_id);
            assert!((after_z - before_z).abs() < 0.01);
        }
    }
    #[test]
    fn bass_and_treble_drive_separate_envelopes() {
        let mut visual = Visual::default();
        let mut feature = Features::default();
        feature.bands[1] = 0.8;
        visual.update(&feature, 0.1, &Mapping::default());
        assert!(visual.bass > 0.0);
        assert_eq!(visual.high, 0.0);
        feature.bands[5] = 0.9;
        visual.update(&feature, 0.1, &Mapping::default());
        assert!(visual.high > 0.0);
    }
}

struct PostProcess {
    target: RenderTarget,
    material: Material,
    blur: Material,
    sky: Material,
    bloom_a: RenderTarget,
    bloom_b: RenderTarget,
    lighting: Material,
    laser: Material,
    fire: Material,
    smoke: Material,
    laser_texture: Texture2D,
    sign: RenderTarget,
    sign_font: Font,
    size: (u32, u32),
}
impl PostProcess {
    fn new(width: u32, height: u32) -> Self {
        use macroquad::miniquad::{UniformDesc, UniformType};
        let sign = render_target_msaa(768, 192);
        let sign_font = load_ttf_font_from_bytes(include_bytes!("../assets/fonts/ubuntu-mono.ttf"))
            .expect("Ubuntu Mono font");
        sign.texture.set_filter(FilterMode::Linear);
        unsafe {
            get_internal_gl().quad_context.texture_set_min_filter(
                sign.texture.raw_miniquad_id(),
                macroquad::miniquad::FilterMode::Linear,
                macroquad::miniquad::MipmapFilterMode::Linear,
            );
        }
        let target = render_target_ex(
            width,
            height,
            RenderTargetParams {
                sample_count: 4,
                depth: true,
                ..Default::default()
            },
        );
        target.texture.set_filter(FilterMode::Linear);
        unsafe {
            get_internal_gl().quad_context.texture_set_min_filter(
                target.texture.raw_miniquad_id(),
                macroquad::miniquad::FilterMode::Linear,
                macroquad::miniquad::MipmapFilterMode::Linear,
            );
        }
        let bloom_a = render_target((width / 2).max(1), (height / 2).max(1));
        let bloom_b = render_target((width / 2).max(1), (height / 2).max(1));
        bloom_a.texture.set_filter(FilterMode::Linear);
        bloom_b.texture.set_filter(FilterMode::Linear);
        let sky = load_material(
            ShaderSource::Glsl {
                vertex: BLOOM_VERTEX,
                fragment: SKY_FRAGMENT,
            },
            MaterialParams {
                uniforms: vec![
                    UniformDesc::new("SkyTime", UniformType::Float1),
                    UniformDesc::new("SkyEnergy", UniformType::Float1),
                    UniformDesc::new("SkyPulse", UniformType::Float1),
                    UniformDesc::new("SkyResolution", UniformType::Float2),
                ],
                ..Default::default()
            },
        )
        .expect("sky shader");
        let blur = load_material(
            ShaderSource::Glsl {
                vertex: BLOOM_VERTEX,
                fragment: BLUR_FRAGMENT,
            },
            MaterialParams {
                uniforms: vec![
                    UniformDesc::new("Direction", UniformType::Float2),
                    UniformDesc::new("Threshold", UniformType::Float1),
                ],
                ..Default::default()
            },
        )
        .expect("bloom blur shader");
        let material = load_material(
            ShaderSource::Glsl {
                vertex: BLOOM_VERTEX,
                fragment: BLOOM_FRAGMENT,
            },
            MaterialParams {
                textures: vec!["BloomTex".to_owned()],
                uniforms: vec![
                    UniformDesc::new("Bloom", UniformType::Float1),
                    UniformDesc::new("Texel", UniformType::Float2),
                ],
                ..Default::default()
            },
        )
        .expect("bloom shader");
        let lighting = load_material(
            ShaderSource::Glsl {
                vertex: LIGHT_VERTEX,
                fragment: LIGHT_FRAGMENT,
            },
            MaterialParams {
                pipeline_params: macroquad::miniquad::PipelineParams {
                    depth_write: true,
                    depth_test: macroquad::miniquad::Comparison::LessOrEqual,
                    ..Default::default()
                },
                uniforms: vec![
                    UniformDesc::new("Travel", UniformType::Float1),
                    UniformDesc::new("Levels", UniformType::Float4),
                    UniformDesc::new("LeftLight", UniformType::Float4),
                    UniformDesc::new("RightLight", UniformType::Float4),
                    UniformDesc::new("CameraSphere", UniformType::Float4),
                    UniformDesc::new("FireLight", UniformType::Float4),
                    UniformDesc::new("Hit0", UniformType::Float4),
                    UniformDesc::new("Hit1", UniformType::Float4),
                    UniformDesc::new("Hit2", UniformType::Float4),
                    UniformDesc::new("Hit3", UniformType::Float4),
                    UniformDesc::new("HitColor0", UniformType::Float4),
                    UniformDesc::new("HitColor1", UniformType::Float4),
                    UniformDesc::new("HitColor2", UniformType::Float4),
                    UniformDesc::new("HitColor3", UniformType::Float4),
                    UniformDesc::new("Hit4", UniformType::Float4),
                    UniformDesc::new("HitColor4", UniformType::Float4),
                    UniformDesc::new("Hit5", UniformType::Float4),
                    UniformDesc::new("HitColor5", UniformType::Float4),
                    UniformDesc::new("Hit6", UniformType::Float4),
                    UniformDesc::new("HitColor6", UniformType::Float4),
                    UniformDesc::new("Hit7", UniformType::Float4),
                    UniformDesc::new("HitColor7", UniformType::Float4),
                ],
                ..Default::default()
            },
        )
        .expect("lighting shader");
        use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, Equation};
        // A seamless radial intensity profile; mipmaps reduce shimmer at distance.
        let mut beam_pixels = vec![255u8; 64 * 64 * 4];
        for y in 0..64 {
            for x in 0..64 {
                let angle = x as f32 * std::f32::consts::TAU / 63.0;
                let value = ((0.72 + 0.28 * angle.cos()) * 255.0) as u8;
                let i = (y * 64 + x) * 4;
                beam_pixels[i] = value;
                beam_pixels[i + 1] = value;
                beam_pixels[i + 2] = value;
            }
        }
        let laser_texture = Texture2D::from_rgba8(64, 64, &beam_pixels);
        laser_texture.set_filter(FilterMode::Linear);
        unsafe {
            let id = laser_texture.raw_miniquad_id();
            let gl = get_internal_gl();
            gl.quad_context.texture_generate_mipmaps(id);
            gl.quad_context.texture_set_min_filter(
                id,
                macroquad::miniquad::FilterMode::Linear,
                macroquad::miniquad::MipmapFilterMode::Linear,
            );
        }
        let laser = load_material(
            ShaderSource::Glsl {
                vertex: LASER_VERTEX,
                fragment: LASER_FRAGMENT,
            },
            MaterialParams {
                uniforms: vec![UniformDesc::new("CameraSphere", UniformType::Float4)],
                pipeline_params: macroquad::miniquad::PipelineParams {
                    // Miniquad OpenGL disables depth testing when depth_write is false.
                    depth_write: true,
                    depth_test: macroquad::miniquad::Comparison::LessOrEqual,
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::Value(BlendValue::SourceAlpha),
                        BlendFactor::One,
                    )),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .expect("laser shader");
        let fire = load_material(
            ShaderSource::Glsl {
                vertex: EFFECT_VERTEX,
                fragment: FIRE_FRAGMENT,
            },
            MaterialParams {
                uniforms: vec![UniformDesc::new("EffectAge", UniformType::Float1)],
                pipeline_params: macroquad::miniquad::PipelineParams {
                    depth_write: true,
                    depth_test: macroquad::miniquad::Comparison::LessOrEqual,
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::Value(BlendValue::SourceAlpha),
                        BlendFactor::One,
                    )),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .expect("fire shader");
        let smoke = load_material(
            ShaderSource::Glsl {
                vertex: EFFECT_VERTEX,
                fragment: SMOKE_FRAGMENT,
            },
            MaterialParams {
                uniforms: vec![
                    UniformDesc::new("EffectAge", UniformType::Float1),
                    UniformDesc::new("SmokeCenter", UniformType::Float4),
                ],
                pipeline_params: macroquad::miniquad::PipelineParams {
                    depth_write: true,
                    depth_test: macroquad::miniquad::Comparison::LessOrEqual,
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::Value(BlendValue::SourceAlpha),
                        BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                    )),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .expect("smoke shader");
        Self {
            target,
            material,
            blur,
            sky,
            bloom_a,
            bloom_b,
            lighting,
            laser,
            fire,
            smoke,
            laser_texture,
            sign,
            sign_font,
            size: (width, height),
        }
    }
}
const BLOOM_VERTEX: &str = r#"#version 100
attribute vec3 position; attribute vec2 texcoord; attribute vec4 color0;
varying lowp vec2 uv; varying lowp vec4 color;
uniform mat4 Model; uniform mat4 Projection;
void main() { gl_Position=Projection*Model*vec4(position,1.0); uv=texcoord; color=color0/255.0; }
"#;
const BLOOM_FRAGMENT: &str = r#"#version 100
precision mediump float;
varying lowp vec2 uv; varying lowp vec4 color;
uniform sampler2D Texture; uniform sampler2D BloomTex; uniform float Bloom; uniform vec2 Texel;
void main() { vec3 scene=texture2D(Texture,uv).rgb; vec3 glow=texture2D(BloomTex,uv).rgb; gl_FragColor=vec4(scene+glow*Bloom,1.0)*color; }
"#;
const BLUR_FRAGMENT: &str = r#"#version 100
precision mediump float;
varying lowp vec2 uv; varying lowp vec4 color;
uniform sampler2D Texture; uniform vec2 Direction; uniform float Threshold;
vec3 sampleBright(vec2 p) { vec3 c=texture2D(Texture,p).rgb; float m=max(max(c.r,c.g),c.b); return Threshold < 0.0 ? c : c*smoothstep(Threshold,Threshold+0.25,m); }
void main() { vec3 c=sampleBright(uv)*0.227027;
 c+=(sampleBright(uv+Direction*1.384615)+sampleBright(uv-Direction*1.384615))*0.316216;
 c+=(sampleBright(uv+Direction*3.230769)+sampleBright(uv-Direction*3.230769))*0.070270;
 gl_FragColor=vec4(c,1.0)*color; }
"#;
const LIGHT_VERTEX: &str = r#"#version 100
attribute vec3 position; attribute vec2 texcoord; attribute vec4 color0; attribute vec4 normal;
uniform mat4 Model; uniform mat4 Projection;
varying highp vec3 worldPos; varying highp vec3 worldNormal; varying lowp vec4 baseColor;
void main() { worldPos=(Model*vec4(position,1.0)).xyz; worldNormal=normalize(mat3(Model)*normal.xyz); gl_Position=Projection*Model*vec4(position,1.0); baseColor=color0/255.0; }
"#;
const LIGHT_FRAGMENT: &str = r#"#version 100
precision highp float;
varying highp vec3 worldPos; varying highp vec3 worldNormal; varying lowp vec4 baseColor;
uniform float Travel; uniform vec4 Levels; uniform vec4 LeftLight; uniform vec4 RightLight; uniform vec4 CameraSphere; uniform vec4 FireLight;
uniform vec4 Hit0; uniform vec4 Hit1; uniform vec4 Hit2; uniform vec4 Hit3;
uniform vec4 Hit4; uniform vec4 Hit5; uniform vec4 Hit6; uniform vec4 Hit7;
uniform vec4 HitColor0; uniform vec4 HitColor1; uniform vec4 HitColor2; uniform vec4 HitColor3;
uniform vec4 HitColor4; uniform vec4 HitColor5; uniform vec4 HitColor6; uniform vec4 HitColor7;
vec3 impact(vec4 p, vec4 c) { if (distance(worldPos,CameraSphere.xyz)<CameraSphere.w) return vec3(0.0); vec3 d=p.xyz-worldPos; float facing=max(dot(normalize(worldNormal),normalize(d+vec3(0.00001))),0.0); return c.rgb * p.w * 1.8 * facing * exp(-dot(d,d)*0.09); }
void main() {
 float phase=(worldPos.z+2.0-Travel)*1.7951958;
 float longitudinal=0.72+0.28*cos(phase);
 float dist=max(0.0,-worldPos.z); float width=dist<20.79?7.0:19.0;
 float proximity=exp(-pow((dist-20.79)/width,2.0));
 float farFade=1.0-smoothstep(75.0,150.0,dist);
 float response=pow(max(Levels.x,0.0),0.72);
 float energy=response*(0.15+1.6*proximity)*farFade;
 float dxL=worldPos.x+7.1; float dxR=worldPos.x-7.1;
 float vertical=max(worldPos.y,0.0);
 float directL=exp(-dxL*dxL*0.055)*exp(-vertical*0.18)*longitudinal;
 float directR=exp(-dxR*dxR*0.055)*exp(-vertical*0.18)*longitudinal;
 float fillL=exp(-abs(dxL)*0.15)*exp(-vertical*0.10)*0.17;
 float fillR=exp(-abs(dxR)*0.15)*exp(-vertical*0.10)*0.17;
 vec3 light=(LeftLight.rgb*(directL*0.52+fillL)+RightLight.rgb*(directR*0.52+fillR))*energy;
 vec3 fireL=vec3(-9.7,FireLight.y,FireLight.z)-worldPos;
 vec3 fireR=vec3(9.7,FireLight.y,FireLight.z)-worldPos;
 float warmL=exp(-dot(fireL,fireL)*0.010)*(0.25+0.75*max(dot(normalize(worldNormal),normalize(fireL+vec3(0.0001))),0.0));
 float warmR=exp(-dot(fireR,fireR)*0.010)*(0.25+0.75*max(dot(normalize(worldNormal),normalize(fireR+vec3(0.0001))),0.0));
 light+=vec3(1.0,0.26,0.045)*FireLight.w*(warmL+warmR)*1.35;
 light += impact(Hit0,HitColor0)+impact(Hit1,HitColor1)+impact(Hit2,HitColor2)+impact(Hit3,HitColor3)+impact(Hit4,HitColor4)+impact(Hit5,HitColor5)+impact(Hit6,HitColor6)+impact(Hit7,HitColor7);
 vec3 lit=baseColor.rgb+light;
 // Fade far geometry into the dark atmospheric horizon before the far clip.
 float fog=smoothstep(165.0,230.0,-worldPos.z);
 gl_FragColor=vec4(mix(lit,vec3(0.018,0.015,0.035),fog),baseColor.a);
}
"#;

fn draw_sign(texture: &Texture2D, z: f32) {
    let mesh = Mesh {
        vertices: vec![
            Vertex::new(-6.8, 7.0, z, 0.0, 0.0, WHITE),
            Vertex::new(6.8, 7.0, z, 1.0, 0.0, WHITE),
            Vertex::new(6.8, 9.8, z, 1.0, 1.0, WHITE),
            Vertex::new(-6.8, 9.8, z, 0.0, 1.0, WHITE),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: Some(texture.clone()),
    };
    draw_mesh(&mesh);
}
impl Visual {
    fn render_sign(&self, target: &RenderTarget, font: &Font, time: f32) {
        set_camera(&Camera2D {
            render_target: Some(target.clone()),
            ..Camera2D::from_display_rect(Rect::new(0.0, 0.0, 768.0, 192.0))
        });
        clear_background(Color::new(0.018, 0.025, 0.055, 1.0));
        draw_rectangle_lines(
            4.0,
            4.0,
            760.0,
            184.0,
            5.0,
            Color::new(0.08, 0.85, 1.0, 1.0),
        );
        draw_rectangle_lines(
            11.0,
            11.0,
            746.0,
            170.0,
            2.0,
            Color::new(0.7, 0.08, 0.7, 1.0),
        );
        let label = if self.title.is_empty() {
            "NO TRACK SELECTED"
        } else {
            self.title.as_str()
        };
        let mut font_size = 58u16;
        while font_size > 18 && measure_text(label, Some(font), font_size, 1.0).width > 710.0 {
            font_size -= 1;
        }
        let mut text = label.to_owned();
        while measure_text(&text, Some(font), font_size, 1.0).width > 710.0
            && text.chars().count() > 1
        {
            text.pop();
        }
        let text_width = measure_text(&text, Some(font), font_size, 1.0).width;
        draw_text_ex(
            &text,
            (768.0 - text_width) * 0.5,
            88.0,
            TextParams {
                font: Some(font),
                font_size,
                color: WHITE,
                ..Default::default()
            },
        );
        draw_rectangle(35.0, 132.0, 698.0, 20.0, Color::new(0.12, 0.14, 0.22, 1.0));
        let progress = if self.duration > 0.0 {
            (time / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        };
        draw_rectangle(
            35.0,
            132.0,
            698.0 * progress,
            20.0,
            Color::new(0.05, 0.9, 1.0, 1.0),
        );
    }
}

// World-space flame mesh, ballistic sparks, and a ray-marched smoke volume.
fn draw_cannon_burst(z: f32, age: f32, strength: f32, fire: &Material, smoke: &Material) {
    let strength = strength.clamp(0.0, 1.5);
    for side in [-1.0f32, 1.0] {
        let x = side * 9.7;
        if age < 0.7 {
            let envelope = (age / 0.10).min(1.0) * ((0.7 - age) / 0.3).min(1.0);
            let mut vertices = Vec::with_capacity(143);
            let mut indices = Vec::with_capacity(720);
            for row in 0..=12 {
                let h = row as f32 / 12.0;
                let taper = (1.0 - h).powf(0.55);
                for segment in 0..=10 {
                    let a = segment as f32 * std::f32::consts::TAU / 10.0;
                    let turbulence = 0.82 + 0.18 * (age * 24.0 + h * 17.0 + a * 3.0).sin();
                    let radius = (0.70 + 0.18 * h) * taper * turbulence * envelope.max(0.05);
                    let p = vec3(
                        x + a.cos() * radius + side * h * 0.18,
                        0.68 + h * (7.0 + strength * 1.3) * envelope,
                        z + a.sin() * radius,
                    );
                    vertices.push(Vertex::new2(
                        p,
                        vec2(segment as f32 / 10.0, h),
                        Color::new(1.0, 1.0, 1.0, envelope.min(1.0)),
                    ));
                }
            }
            for row in 0..12u16 {
                for segment in 0..10u16 {
                    let a = row * 11 + segment;
                    let b = a + 11;
                    indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
                }
            }
            fire.set_uniform("EffectAge", age);
            gl_use_material(fire);
            draw_mesh(&Mesh {
                vertices,
                indices,
                texture: None,
            });
            gl_use_default_material();
            // Deterministic ballistic sparks, with short streaks and a hot core.
            for i in 0..22 {
                let seed = i as f32 * 2.39996;
                let t = (age * 1.45 + i as f32 * 0.071).fract();
                let y = 0.85 + t * (7.2 + strength * 1.3) - t * t * 1.7;
                let spread = 0.20 + t * 1.65;
                let pos = vec3(x + seed.sin() * spread, y, z + seed.cos() * spread * 0.65);
                let tail = vec3(
                    -seed.sin() * 0.08,
                    -0.15 - 0.20 * (1.0 - t),
                    -seed.cos() * 0.04,
                );
                draw_line_3d(
                    pos,
                    pos + tail,
                    Color::new(1.0, 0.58 + 0.30 * (1.0 - t), 0.18, envelope),
                );
            }
        }
        if age > 0.05 && age < 2.45 {
            let fade = (age / 0.3).min(1.0) * ((2.45 - age) / 0.9).min(1.0);
            let center = vec3(x, 3.4 + age * 1.35, z);
            smoke.set_uniform("EffectAge", age);
            smoke.set_uniform(
                "SmokeCenter",
                vec4(center.x, center.y, center.z, fade * strength.min(1.0)),
            );
            gl_use_material(smoke);
            cube(center, vec3(5.04, 7.0, 5.04), WHITE);
            gl_use_default_material();
        }
    }
}

// Thin 3D laser volume; its glow comes from the post-process bloom, not layered billboards.
fn laser_ribbon(start: Vec3, end: Vec3, tint: Color, strength: f32, texture: &Texture2D) {
    let dir = (end - start).normalize_or_zero();
    if dir.length_squared() < 0.1 {
        return;
    }
    let axis = if dir.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
    let u = dir.cross(axis).normalize_or_zero();
    let v = dir.cross(u).normalize_or_zero();
    let mut vertices = Vec::with_capacity(18);
    let mut indices = Vec::with_capacity(48);
    let c = Color::new(tint.r, tint.g, tint.b, strength.clamp(0.0, 1.0));
    for i in 0..=8 {
        let angle = i as f32 * std::f32::consts::TAU / 8.0;
        let radial = (u * angle.cos() + v * angle.sin()) * 0.09;
        vertices.push(Vertex::new2(start + radial, vec2(i as f32 / 8.0, 0.0), c));
        vertices.push(Vertex::new2(end + radial, vec2(i as f32 / 8.0, 1.0), c));
    }
    for i in 0..8u16 {
        let a = i * 2;
        let b = (i + 1) * 2;
        indices.extend_from_slice(&[a, b, a + 1, b, b + 1, a + 1]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: Some(texture.clone()),
    });
}
// A faint 3D cone represents airborne light from a moving spotlight.
fn spotlight_cone(start: Vec3, end: Vec3, tint: Color, strength: f32) {
    let direction = (end - start).normalize_or_zero();
    if direction.length_squared() < 0.1 {
        return;
    }
    let axis = if direction.y.abs() > 0.95 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let u = direction.cross(axis).normalize_or_zero();
    let v = direction.cross(u).normalize_or_zero();
    let radius = ((end - start).length() * 0.035).min(4.0);
    let mut vertices = Vec::with_capacity(14);
    let mut indices = Vec::with_capacity(36);
    let c = Color::new(tint.r, tint.g, tint.b, (strength * 0.04).clamp(0.0, 0.06));
    vertices.push(Vertex::new2(start, Vec2::ZERO, c));
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        vertices.push(Vertex::new2(
            end + (u * a.cos() + v * a.sin()) * radius,
            Vec2::ZERO,
            c,
        ));
    }
    for i in 0..12u16 {
        indices.extend_from_slice(&[0, i + 1, (i + 1) % 12 + 1]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}
#[derive(Clone, Copy)]
struct LaserBeam {
    start: Vec3,
    end: Vec3,
    tint: Color,
    strength: f32,
    hit: bool,
}
#[derive(Clone, Copy)]
struct Collider {
    center: Vec3,
    half: Vec3,
}
fn ray_box(origin: Vec3, direction: Vec3, collider: Collider) -> Option<f32> {
    let min = (collider.center - collider.half).to_array();
    let max = (collider.center + collider.half).to_array();
    let o = origin.to_array();
    let d = direction.to_array();
    let mut entry: f32 = 0.0;
    let mut exit: f32 = 500.0;
    for axis in 0..3 {
        if d[axis].abs() < 1e-6 {
            if o[axis] < min[axis] || o[axis] > max[axis] {
                return None;
            }
        } else {
            let a = (min[axis] - o[axis]) / d[axis];
            let b = (max[axis] - o[axis]) / d[axis];
            entry = entry.max(a.min(b));
            exit = exit.min(a.max(b));
        }
        if entry > exit {
            return None;
        }
    }
    if entry > 0.05 { Some(entry) } else { None }
}
fn laser_obstacles(travel: f32) -> Vec<Collider> {
    let mut result = Vec::new();
    for side in [-1.0f32, 1.0] {
        for i in 0..16 {
            let x = side * (15.0 + i as f32 * 4.5);
            let z = -105.0 - (i % 5) as f32 * 13.0;
            let height = 22.0 + (i * 19 % 31) as f32;
            let width = 4.0 + (i % 3) as f32 * 1.3;
            result.push(Collider {
                center: vec3(x, height * 0.5, z),
                half: vec3(width * 0.5, height * 0.5, 4.0),
            });
            result.push(Collider {
                center: vec3(x, height + 2.0, z),
                half: vec3(width * 0.325, 2.0, 3.0),
            });
        }
        for slot in 0..38 {
            let (world, z) = segment(travel, slot, 7.0);
            if world.rem_euclid(2) == 0 {
                let height = 5.0 + ((world * 17).rem_euclid(9) as f32) * 1.6;
                let x = side * (12.0 + ((world * 11).rem_euclid(5) as f32) * 3.0);
                result.push(Collider {
                    center: vec3(x, height * 0.5 - 0.3, z),
                    half: vec3(2.4, height * 0.5, 2.5),
                });
            }
            if world.rem_euclid(16) == 1 {
                result.push(Collider {
                    center: vec3(side * 8.0, 5.0, z),
                    half: vec3(0.275, 5.0, 0.325),
                });
            }
        }
    }
    for slot in 0..38 {
        let (world, z) = segment(travel, slot, 7.0);
        if world.rem_euclid(16) == 1 {
            result.push(Collider {
                center: vec3(0.0, 10.0, z),
                half: vec3(8.25, 0.35, 0.325),
            });
            result.push(Collider {
                center: vec3(0.0, 8.4, z + 0.39),
                half: vec3(6.8, 1.4, 0.08),
            });
        }
    }
    result
}
fn clip_laser(origin: Vec3, direction: Vec3, obstacles: &[Collider]) -> (Vec3, bool) {
    let mut distance = 400.0f32;
    let mut hit = false;
    for &obstacle in obstacles {
        if let Some(t) = ray_box(origin, direction, obstacle) {
            if t < distance {
                distance = t;
                hit = true;
            }
        }
    }
    if direction.y < -1e-5 {
        let t = (0.025 - origin.y) / direction.y;
        let point = origin + direction * t;
        if t > 0.05 && t < distance && point.x.abs() <= 9.0 && point.z >= -180.0 && point.z <= 10.0
        {
            distance = t;
            hit = true;
        }
    }
    (origin + direction * distance, hit)
}
impl Visual {
    fn city_lasers(
        &self,
        time: f32,
        travel: f32,
        energy: f32,
        high: f32,
        transient: f32,
        mapping: &Mapping,
    ) -> Vec<LaserBeam> {
        let intensity = mapping.laser_intensity.max(0.0) * mapping.background_reactivity.max(0.0);
        if intensity <= 0.0 || energy <= 0.01 {
            return Vec::new();
        }
        let obstacles = laser_obstacles(travel);
        let has_beat = self.bpm > 0.0 && self.beat_confidence >= 0.2;
        let beat = time.max(0.0) * self.bpm / 60.0 + self.beat_offset;
        let beat_number = if has_beat {
            beat.floor() as i64
        } else {
            self.laser_events as i64
        };
        let rhythm = if has_beat {
            (-beat.rem_euclid(1.0) * 15.0).exp()
        } else {
            self.pulse
        };
        let flash = mapping.flash.clamp(0.0, 1.0);
        let flare =
            (0.48 + 0.35 * high + flash * (0.38 * rhythm + transient * 0.25)).clamp(0.0, 1.0);
        let palette = [
            color(0.06, 0.85, 1.0),
            color(0.9, 0.06, 0.75),
            color(0.36, 0.14, 1.0),
            color(0.7, 0.9, 1.0),
        ];
        let mut sources: Vec<(f32, usize, Vec3, f32)> = Vec::new();
        for side in [-1.0f32, 1.0] {
            for projector in 0..12 {
                let i = projector;
                let height = 22.0 + (i * 19 % 31) as f32;
                sources.push((
                    side,
                    projector,
                    vec3(
                        side * (15.0 + i as f32 * 4.5),
                        height + 4.5,
                        -105.0 - (i % 5) as f32 * 13.0,
                    ),
                    1.0,
                ));
            }
            for slot in 0..24 {
                let (world, z) = segment(travel, slot, 7.0);
                if matches!(world.rem_euclid(16), 2 | 6 | 10) && z < -8.0 && z > -140.0 {
                    let height = 5.0 + ((world * 17).rem_euclid(9) as f32) * 1.6;
                    let x = side * (12.0 + ((world * 11).rem_euclid(5) as f32) * 3.0);
                    let far = ((z + 140.0) / 30.0).clamp(0.0, 1.0);
                    let near = ((-z - 8.0) / 12.0).clamp(0.0, 1.0);
                    let visibility =
                        far * far * (3.0 - 2.0 * far) * near * near * (3.0 - 2.0 * near);
                    sources.push((side, 3, vec3(x, height + 0.35, z), visibility));
                }
            }
        }
        let mut beams = Vec::new();
        for (side, projector, source, visibility) in sources {
            let step = if flash > 0.05 { beat_number } else { 0 };
            let tint = palette[(step + projector as i64).rem_euclid(4) as usize];
            let sweep_speed = 0.35 + (projector % 7) as f32 * 0.14;
            let sweep = (time * 2.0 * sweep_speed * mapping.motion + projector as f32 * 0.8).sin();
            let fan_width = 1.8 + energy * 2.6 + rhythm * flash * 0.9;
            let flicker =
                1.0 - flash * (0.15 + 0.15 * (time * 33.0 + projector as f32 * 2.4).sin());
            let strength =
                (intensity * energy.sqrt() * flare * flicker).clamp(0.0, 1.0) * visibility;
            // The lowest fan ray was aimed directly at the road.
            for beam in -2..=3 {
                let spread = beam as f32 * fan_width;
                let target = vec3(
                    side * (-4.0 + sweep * 9.0 + spread),
                    10.0 + projector as f32 * 3.0 + sweep * 2.0 + spread * 0.65,
                    source.z + 45.0,
                );
                let direction = (target - source).normalize_or_zero();
                if direction.length_squared() < 0.1 {
                    continue;
                }
                let (end, hit) = clip_laser(source, direction, &obstacles);
                // Suppress any other fan ray that would land on the road first.
                if hit && (end.y - 0.025).abs() < 0.001 && end.x.abs() <= 9.0 {
                    continue;
                }
                beams.push(LaserBeam {
                    start: source,
                    end,
                    tint,
                    strength: strength * if beam == 0 { 1.0 } else { 0.8 },
                    hit,
                });
            }
        }
        beams
    }
}
const EFFECT_VERTEX: &str = r#"#version 100
attribute vec3 position; attribute vec2 texcoord; attribute vec4 color0; attribute vec4 normal;
uniform mat4 Model; uniform mat4 Projection;
varying highp vec3 pWorld; varying highp vec3 nWorld; varying mediump vec2 uv; varying lowp vec4 tint;
void main(){ vec4 p=Model*vec4(position,1.0); pWorld=p.xyz; nWorld=normalize(mat3(Model)*normal.xyz); uv=texcoord; tint=color0/255.0; gl_Position=Projection*p; }
"#;
const FIRE_FRAGMENT: &str = r#"#version 100
precision highp float;
varying highp vec3 pWorld; varying mediump vec2 uv; varying lowp vec4 tint; uniform float EffectAge;
void main(){
 float h=uv.y;
 float swirl=sin(pWorld.y*5.7-EffectAge*31.0+sin(pWorld.x*8.0+pWorld.z*6.0)*1.8);
 float tongues=sin(pWorld.y*10.0-EffectAge*47.0+uv.x*18.85);
 float f=clamp(0.88+0.20*swirl+0.15*tongues,0.35,1.0);
 vec3 hot=mix(vec3(1.0,0.98,0.72),vec3(1.0,0.23,0.018),smoothstep(0.0,0.95,h));
 float opacity=tint.a*(1.0-smoothstep(0.76,1.0,h))*f;
 gl_FragColor=vec4(hot,opacity);
}
"#;
const SMOKE_FRAGMENT: &str = r#"#version 100
precision highp float;
varying highp vec3 pWorld; varying highp vec3 nWorld; uniform float EffectAge; uniform vec4 SmokeCenter;
float hash3(vec3 p){ return fract(sin(dot(p,vec3(127.1,311.7,74.7)))*43758.5453); }
float noise3(vec3 p){ vec3 i=floor(p), f=fract(p); f=f*f*(3.0-2.0*f);
 return mix(mix(mix(hash3(i),hash3(i+vec3(1,0,0)),f.x),mix(hash3(i+vec3(0,1,0)),hash3(i+vec3(1,1,0)),f.x),f.y),
 mix(mix(hash3(i+vec3(0,0,1)),hash3(i+vec3(1,0,1)),f.x),mix(hash3(i+vec3(0,1,1)),hash3(i+vec3(1,1,1)),f.x),f.y),f.z); }
void main(){
 vec3 eye=vec3(0.0,2.4,0.0); vec3 ray=normalize(pWorld-eye);
 if(dot(ray,nWorld)>=0.0) discard;
 vec3 halfSize=vec3(2.52,3.5,2.52); vec3 inv=1.0/(ray+vec3(0.000001));
 vec3 a=(SmokeCenter.xyz-halfSize-eye)*inv, b=(SmokeCenter.xyz+halfSize-eye)*inv;
 vec3 lo=min(a,b), hi=max(a,b); float nearT=max(max(lo.x,lo.y),max(lo.z,0.0)); float farT=min(min(hi.x,hi.y),hi.z);
 if(farT<=nearT) discard;
 float stepSize=(farT-nearT)/20.0, density=0.0;
 for(int i=0;i<20;i++){
   vec3 q=eye+ray*(nearT+(float(i)+0.5)*stepSize)-SmokeCenter.xyz;
   vec3 advect=q*1.35+vec3(0.0,-EffectAge*1.45,0.0);
   float n=noise3(advect)*0.65+noise3(advect*2.13+11.0)*0.35;
   q.x += 0.20*sin(q.y*2.4+EffectAge*2.0);
   float shape=1.0-length(q/vec3(2.17,3.22,2.17));
   float billows=smoothstep(0.30,0.68,n+shape*0.35);
   density+=max(0.0,shape)*billows*stepSize;
 }
 float alpha=(1.0-exp(-density*2.1))*SmokeCenter.w*0.88;
 if(alpha<0.012) discard;
 vec3 smoke=mix(vec3(0.32,0.35,0.41),vec3(0.68,0.66,0.68),clamp(density*0.7,0.0,1.0));
 smoke+=vec3(0.20,0.055,0.01)*max(0.0,1.0-EffectAge/0.8);
 gl_FragColor=vec4(smoke,alpha);
}
"#;

const LASER_VERTEX: &str = r#"#version 100
attribute vec3 position; attribute vec2 texcoord; attribute vec4 color0; uniform mat4 Model; uniform mat4 Projection; varying lowp vec4 color; varying highp vec3 worldPos; varying mediump vec2 uv;
void main() { vec4 p=Model*vec4(position,1.0); worldPos=p.xyz; gl_Position=Projection*p; color=color0/255.0; uv=texcoord; }
"#;
const LASER_FRAGMENT: &str = r#"#version 100
precision highp float; varying lowp vec4 color; varying highp vec3 worldPos; varying mediump vec2 uv; uniform vec4 CameraSphere; uniform sampler2D Texture;
void main() { if(distance(worldPos,CameraSphere.xyz)<CameraSphere.w) discard; gl_FragColor=color*texture2D(Texture,uv); }
"#;
impl Visual {
    /// Diagnostic frame: a cyan beam behind an opaque box and a red beam in front.
    pub fn draw_depth_audit(&self) {
        let width = screen_width().max(1.0) as u32;
        let height = screen_height().max(1.0) as u32;
        let mut state = self.post.borrow_mut();
        if state.as_ref().map(|p| p.size) != Some((width, height)) {
            *state = Some(PostProcess::new(width, height));
        }
        let post = state.as_ref().unwrap();
        set_camera(&Camera3D {
            render_target: Some(post.target.clone()),
            position: vec3(0.0, 0.0, 0.0),
            target: vec3(0.0, 0.0, -10.0),
            up: Vec3::Y,
            fovy: 60.0_f32.to_radians(),
            z_near: 0.1,
            z_far: 100.0,
            ..Default::default()
        });
        clear_background(BLACK);
        gl_use_material(&post.lighting);
        cube(
            vec3(0.0, 0.0, -10.0),
            vec3(6.0, 6.0, 2.0),
            color(0.12, 0.12, 0.12),
        );
        post.laser
            .set_uniform("CameraSphere", vec4(0.0, 0.0, 0.0, 0.0));
        gl_use_material(&post.laser);
        laser_ribbon(
            vec3(-12.0, 0.0, -20.0),
            vec3(12.0, 0.0, -20.0),
            color(0.0, 1.0, 1.0),
            1.0,
            &post.laser_texture,
        );
        laser_ribbon(
            vec3(-3.0, -1.2, -5.0),
            vec3(3.0, -1.2, -5.0),
            color(1.0, 0.0, 0.0),
            1.0,
            &post.laser_texture,
        );
        gl_use_default_material();
        set_default_camera();
        unsafe {
            get_internal_gl()
                .quad_context
                .texture_generate_mipmaps(post.target.texture.raw_miniquad_id());
        }
        draw_texture_ex(
            &post.target.texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(width as f32, height as f32)),
                flip_y: true,
                ..Default::default()
            },
        );
    }
}

const SKY_FRAGMENT: &str = r#"#version 100
precision highp float;
varying lowp vec2 uv; varying lowp vec4 color;
uniform float SkyTime; uniform float SkyEnergy; uniform float SkyPulse; uniform vec2 SkyResolution;
float hash(vec2 p) { return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453); }
float noise2(vec2 p) { vec2 i=floor(p); vec2 f=fract(p); f=f*f*(3.0-2.0*f); return mix(mix(hash(i),hash(i+vec2(1.0,0.0)),f.x),mix(hash(i+vec2(0.0,1.0)),hash(i+vec2(1.0,1.0)),f.x),f.y); }
void main() {
 vec2 p=gl_FragCoord.xy/SkyResolution;
 vec2 q=(p-vec2(0.5,0.47))*vec2(SkyResolution.x/SkyResolution.y,1.0);
 float halo=exp(-dot(q*vec2(1.15,1.8),q*vec2(1.15,1.8))*3.3);
 float energy=clamp(SkyEnergy*0.7+SkyPulse*0.3,0.0,1.0);
 vec2 cloudUV=p*vec2(7.0,3.6)+vec2(SkyTime*0.009,0.0);
 float clouds=noise2(cloudUV)*0.62+noise2(cloudUV*2.03)*0.26+noise2(cloudUV*4.07)*0.12;
 clouds=smoothstep(0.43,0.77,clouds);
 float heightMask=smoothstep(0.20,0.38,p.y)*(1.0-smoothstep(0.88,1.0,p.y));
 vec3 sky=vec3(0.006,0.010,0.027)+vec3(0.09,0.055,0.19)*halo*(0.55+energy*1.25);
 sky+=clouds*heightMask*vec3(0.07,0.045,0.13)*(0.65+halo*(0.65+energy*1.4));
 gl_FragColor=vec4(sky,1.0)*color;
}
"#;
