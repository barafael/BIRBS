use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat},
    shader::ShaderRef,
    sprite_render::{Material2d, Material2dPlugin},
};
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use boids_core::{
    Boid, BoidsParams, Bounds, FlockStats, Food, FoodParams, Predator, PredatorParams,
};
use rand::Rng;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "birbs — boids".into(),
                    resolution: (1024u32, 768u32).into(),
                    fit_canvas_to_parent: true,
                    ..default()
                }),
                ..default()
            }),
            EguiPlugin::default(),
            Material2dPlugin::<NebulaMaterial>::default(),
        ))
        .insert_resource(ClearColor(Color::BLACK))
        .init_resource::<SimParams>()
        .init_resource::<FoodState>()
        .init_resource::<PredatorState>()
        .add_systems(Startup, setup)
        .add_systems(EguiPrimaryContextPass, ui)
        .add_systems(
            Update,
            (
                handle_keys,
                spawn_food_and_predators,
                step_boids,
                sync_sprites,
                sync_food,
                sync_predators,
                animate_bg,
            )
                .chain(),
        )
        .run();
}

// ─── Resources ───────────────────────────────────────────────────────────────

#[derive(Resource)]
struct SimParams {
    boids: BoidsParams,
    food: FoodParams,
    predator: PredatorParams,
    count: usize,
    needs_respawn: bool,
    needs_redirect: bool,
}

impl Default for SimParams {
    fn default() -> Self {
        Self {
            boids: BoidsParams::default(),
            food: FoodParams::default(),
            predator: PredatorParams::default(),
            count: 200,
            needs_respawn: false,
            needs_redirect: false,
        }
    }
}

// ─── Components ──────────────────────────────────────────────────────────────

#[derive(Resource)]
struct Flock(Vec<Boid>);

#[derive(Resource)]
struct BoidAssets {
    body_mesh: Handle<Mesh>,
    wing_mesh: Handle<Mesh>,
    food_mesh: Handle<Mesh>,
    food_material: Handle<ColorMaterial>,
    predator_mesh: Handle<Mesh>,
    predator_material: Handle<ColorMaterial>,
}

#[derive(Component)]
struct BoidSprite(usize);

#[derive(Component)]
struct Wing {
    side: f32, // +1.0 left, -1.0 right
}

#[derive(Resource, Default)]
struct PrevAngles(Vec<f32>);

#[derive(Resource, Default)]
struct WingStates(Vec<f32>);

#[derive(Resource, Default)]
struct FoodState {
    items: Vec<Food>,
    spawn_timer: f32,
}

#[derive(Component)]
struct FoodSprite(usize);

#[derive(Resource, Default)]
struct PredatorState {
    items: Vec<Predator>,
    spawn_timer: f32,
}

#[derive(Component)]
struct PredatorSprite(usize);

#[derive(Component)]
struct NebulaBg;

#[derive(Resource)]
struct NebulaState {
    image: Handle<Image>,
    bg_mesh: Handle<Mesh>,
    seed: f32,
}

#[derive(Asset, AsBindGroup, TypePath, Clone)]
struct NebulaMaterial {
    #[texture(0)]
    #[sampler(1)]
    texture: Handle<Image>,
}

impl Material2d for NebulaMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/nebula.wgsl".into()
    }
}

// ─── Systems ─────────────────────────────────────────────────────────────────

const NEBULA_W: u32 = 128;
const NEBULA_H: u32 = 128;
const NEBULA_SPEED: f32 = 0.15;

fn setup(
    mut commands: Commands,
    params: Res<SimParams>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut nebula_materials: ResMut<Assets<NebulaMaterial>>,
) {
    commands.spawn(Camera2d);

    // Nebula background — low-res procedural texture with wavy distortion shader
    let seed: f32 = rand::thread_rng().gen_range(0.0..1000.0);
    let pixels = generate_nebula_pixels(seed, 0.0);
    let image = Image::new(
        Extent3d {
            width: NEBULA_W,
            height: NEBULA_H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    let image_handle = images.add(image);
    let bg_mesh = meshes.add(Rectangle::new(2048.0, 2048.0));
    let nebula_mat = nebula_materials.add(NebulaMaterial {
        texture: image_handle.clone(),
    });
    commands.spawn((
        Mesh2d(bg_mesh.clone()),
        MeshMaterial2d(nebula_mat),
        Transform::from_translation(Vec3::new(0.0, 0.0, -10.0)),
        NebulaBg,
    ));
    commands.insert_resource(NebulaState {
        image: image_handle,
        bg_mesh,
        seed,
    });

    // Boid assets
    let assets = BoidAssets {
        body_mesh: meshes.add(Triangle2d::new(
            Vec2::new(4.0, 0.0),   // nose
            Vec2::new(-2.0, 1.5),  // left
            Vec2::new(-2.0, -1.5), // right
        )),
        wing_mesh: meshes.add(Triangle2d::new(
            Vec2::new(0.0, 0.0),  // base (at body)
            Vec2::new(-4.0, 4.0), // tip (swept back and out)
            Vec2::new(-3.0, 0.0), // trailing edge
        )),
        food_mesh: meshes.add(Circle::new(4.0)),
        food_material: materials.add(ColorMaterial::from_color(Color::srgb(0.4, 1.0, 0.5))),
        predator_mesh: meshes.add(Triangle2d::new(
            Vec2::new(10.0, 0.0),  // nose
            Vec2::new(-6.0, 5.0),  // left
            Vec2::new(-6.0, -5.0), // right
        )),
        predator_material: materials.add(ColorMaterial::from_color(Color::srgb(1.0, 0.3, 0.2))),
    };
    let flock = spawn_flock(params.count, 400.0, 300.0);
    let count = flock.0.len();
    let prev_angles = PrevAngles(flock.0.iter().map(|b| b.vy.atan2(b.vx)).collect());
    let wing_states = WingStates(vec![0.0; count]);
    spawn_sprites(&mut commands, count, &assets, &mut materials);
    commands.insert_resource(assets);
    commands.insert_resource(prev_angles);
    commands.insert_resource(wing_states);
    commands.insert_resource(flock);
}

fn spawn_flock(count: usize, half_w: f32, half_h: f32) -> Flock {
    let mut rng = rand::thread_rng();
    Flock(
        (0..count)
            .map(|_| {
                let angle: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
                let speed: f32 = rng.gen_range(60.0..150.0);
                Boid {
                    x: rng.gen_range(-half_w..half_w),
                    y: rng.gen_range(-half_h..half_h),
                    vx: angle.cos() * speed,
                    vy: angle.sin() * speed,
                }
            })
            .collect(),
    )
}

fn spawn_sprites(
    commands: &mut Commands,
    count: usize,
    assets: &BoidAssets,
    materials: &mut Assets<ColorMaterial>,
) {
    for i in 0..count {
        let body_mat = materials.add(ColorMaterial::from_color(Color::srgb(0.9, 0.95, 1.0)));
        let wing_mat = materials.add(ColorMaterial::from_color(Color::srgba(0.8, 0.85, 1.0, 0.6)));
        commands
            .spawn((
                Mesh2d(assets.body_mesh.clone()),
                MeshMaterial2d(body_mat),
                Transform::default(),
                BoidSprite(i),
            ))
            .with_children(|parent| {
                // Left wing
                parent.spawn((
                    Mesh2d(assets.wing_mesh.clone()),
                    MeshMaterial2d(wing_mat.clone()),
                    Transform::from_translation(Vec3::new(-1.0, 1.0, -0.1)),
                    Wing { side: 1.0 },
                ));
                // Right wing (mirrored)
                parent.spawn((
                    Mesh2d(assets.wing_mesh.clone()),
                    MeshMaterial2d(wing_mat),
                    Transform::from_translation(Vec3::new(-1.0, -1.0, -0.1))
                        .with_scale(Vec3::new(1.0, -1.0, 1.0)),
                    Wing { side: -1.0 },
                ));
            });
    }
}

fn handle_keys(keyboard: Res<ButtonInput<KeyCode>>, mut params: ResMut<SimParams>) {
    if keyboard.just_pressed(KeyCode::KeyR) {
        params.needs_respawn = true;
    }
}

fn step_boids(
    mut flock: ResMut<Flock>,
    mut params: ResMut<SimParams>,
    mut prev_angles: ResMut<PrevAngles>,
    mut food_state: ResMut<FoodState>,
    mut pred_state: ResMut<PredatorState>,
    time: Res<Time>,
    window: Query<&Window>,
    mut commands: Commands,
    sprites: Query<Entity, With<BoidSprite>>,
    food_sprites: Query<Entity, With<FoodSprite>>,
    pred_sprites: Query<Entity, With<PredatorSprite>>,
    assets: Res<BoidAssets>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut wing_states: ResMut<WingStates>,
) {
    let Ok(window) = window.single() else { return };
    let half_w = window.width() * 0.5;
    let half_h = window.height() * 0.5;

    if params.needs_respawn {
        params.needs_respawn = false;
        for e in &sprites {
            commands.entity(e).despawn();
        }
        for e in &food_sprites {
            commands.entity(e).despawn();
        }
        for e in &pred_sprites {
            commands.entity(e).despawn();
        }
        *flock = spawn_flock(params.count, half_w, half_h);
        prev_angles.0 = flock.0.iter().map(|b| b.vy.atan2(b.vx)).collect();
        wing_states.0 = vec![0.0; flock.0.len()];
        food_state.items.clear();
        pred_state.items.clear();
        spawn_sprites(&mut commands, flock.0.len(), &assets, &mut materials);
        return;
    }

    if params.needs_redirect {
        params.needs_redirect = false;
        let mut rng = rand::thread_rng();
        for boid in flock.0.iter_mut() {
            let angle: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
            let speed = (boid.vx * boid.vx + boid.vy * boid.vy).sqrt();
            boid.vx = angle.cos() * speed;
            boid.vy = angle.sin() * speed;
        }
    }

    let bounds = Bounds {
        min_x: -half_w,
        max_x: half_w,
        min_y: -half_h,
        max_y: half_h,
    };

    let dt = time.delta_secs();

    // Drift food
    for f in &mut food_state.items {
        f.x += f.vx * dt;
        f.y += f.vy * dt;
        // Soft bounce at boundaries
        if f.x < bounds.min_x || f.x > bounds.max_x {
            f.vx = -f.vx;
        }
        if f.y < bounds.min_y || f.y > bounds.max_y {
            f.vy = -f.vy;
        }
    }

    let result = boids_core::step_world(
        &mut flock.0,
        &params.boids,
        &food_state.items,
        &params.food,
        &mut pred_state.items,
        &params.predator,
        &bounds,
        dt,
    );

    // Remove eaten food
    for &fi in &result.eaten_food_indices {
        if fi < food_state.items.len() {
            food_state.items[fi].alive = false;
        }
    }
    // Despawn food sprites for dead food, then compact
    let mut food_to_remove = Vec::new();
    for (i, f) in food_state.items.iter().enumerate() {
        if !f.alive {
            food_to_remove.push(i);
        }
    }
    for &i in food_to_remove.iter().rev() {
        food_state.items.remove(i);
    }
    // Despawn all food sprites (will be re-synced)
    for e in &food_sprites {
        commands.entity(e).despawn();
    }

    // Remove eaten boids and their sprites
    if !result.eaten_boid_indices.is_empty() {
        // Despawn all boid sprites, remove boids, respawn sprites
        for e in &sprites {
            commands.entity(e).despawn();
        }
        for &bi in &result.eaten_boid_indices {
            if bi < flock.0.len() {
                flock.0.remove(bi);
            }
        }
        prev_angles.0 = flock.0.iter().map(|b| b.vy.atan2(b.vx)).collect();
        wing_states.0 = vec![0.0; flock.0.len()];
        spawn_sprites(&mut commands, flock.0.len(), &assets, &mut materials);
    }

    // Remove predators that have left the screen
    let margin = 200.0;
    let mut pred_to_remove = Vec::new();
    for (i, p) in pred_state.items.iter().enumerate() {
        if !p.hunting && (p.x.abs() > half_w + margin || p.y.abs() > half_h + margin) {
            pred_to_remove.push(i);
        }
    }
    for &i in pred_to_remove.iter().rev() {
        pred_state.items.remove(i);
    }
    // Despawn all predator sprites (will be re-synced)
    for e in &pred_sprites {
        commands.entity(e).despawn();
    }
}

fn sync_sprites(
    flock: Res<Flock>,
    params: Res<SimParams>,
    time: Res<Time>,
    mut prev_angles: ResMut<PrevAngles>,
    mut wing_states: ResMut<WingStates>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut boids_q: Query<(
        &BoidSprite,
        &mut Transform,
        &MeshMaterial2d<ColorMaterial>,
        &Children,
    )>,
    mut wings_q: Query<(&Wing, &mut Transform), Without<BoidSprite>>,
) {
    if prev_angles.0.len() != flock.0.len() {
        prev_angles.0 = flock.0.iter().map(|b| b.vy.atan2(b.vx)).collect();
    }
    if wing_states.0.len() != flock.0.len() {
        wing_states.0 = vec![0.0; flock.0.len()];
    }

    let dt = time.delta_secs();

    for (boid_ref, mut transform, mat_handle, children) in &mut boids_q {
        let i = boid_ref.0;
        if let Some(b) = flock.0.get(i) {
            transform.translation.x = b.x;
            transform.translation.y = b.y;

            let angle = b.vy.atan2(b.vx);
            transform.rotation = Quat::from_rotation_z(angle);

            // Turn rate: angular delta normalized to [-pi, pi]
            let prev = prev_angles.0[i];
            let mut delta = angle - prev;
            if delta > std::f32::consts::PI {
                delta -= std::f32::consts::TAU;
            }
            if delta < -std::f32::consts::PI {
                delta += std::f32::consts::TAU;
            }
            prev_angles.0[i] = angle;

            // Smooth wing extension toward current turn rate, with dead band
            let raw = delta.abs();
            let dead_band = 0.02; // ignore tiny oscillations
            let target = if raw < dead_band {
                0.0
            } else {
                (raw - dead_band).min(0.5)
            };
            wing_states.0[i] += (target - wing_states.0[i]) * (6.0 * dt).min(1.0);

            let wing_scale = 0.6 + wing_states.0[i] * 4.0;
            let turn_dir = delta.signum();

            for child in children.iter() {
                if let Ok((wing, mut wing_tf)) = wings_q.get_mut(child) {
                    let bias = if turn_dir * wing.side > 0.0 { 1.3 } else { 0.8 };
                    let s = wing_scale * bias;
                    wing_tf.scale = Vec3::new(s, s * wing.side.signum(), 1.0);
                }
            }

            // Tint: slow = cool blue, fast = warm orange
            let speed = (b.vx * b.vx + b.vy * b.vy).sqrt();
            let t = ((speed - params.boids.min_speed)
                / (params.boids.max_speed - params.boids.min_speed))
                .clamp(0.0, 1.0);
            // Blue (0.5, 0.6, 1.0) → Orange (1.0, 0.7, 0.2)
            let r = 0.5 + t * 0.5;
            let g = 0.6 + t * 0.1;
            let b_col = 1.0 - t * 0.8;
            if let Some(mat) = materials.get_mut(&mat_handle.0) {
                mat.color = Color::srgb(r, g, b_col);
            }
        }
    }
}

// ─── Food & Predator spawning ───────────────────────────────────────────────

fn spawn_food_and_predators(
    time: Res<Time>,
    window: Query<&Window>,
    mut food_state: ResMut<FoodState>,
    mut pred_state: ResMut<PredatorState>,
    params: Res<SimParams>,
    flock: Res<Flock>,
) {
    let Ok(window) = window.single() else { return };
    let half_w = window.width() * 0.5;
    let half_h = window.height() * 0.5;
    let dt = time.delta_secs();
    let mut rng = rand::thread_rng();

    // Spawn food every ~3 seconds, up to 5 on screen
    food_state.spawn_timer += dt;
    if food_state.spawn_timer > 3.0 && food_state.items.len() < 5 {
        food_state.spawn_timer = 0.0;
        let angle: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
        food_state.items.push(Food {
            x: rng.gen_range(-half_w * 0.8..half_w * 0.8),
            y: rng.gen_range(-half_h * 0.8..half_h * 0.8),
            vx: angle.cos() * params.food.drift_speed,
            vy: angle.sin() * params.food.drift_speed,
            alive: true,
        });
    }

    // Spawn predator every ~15 seconds, max 1 at a time, only if there are boids
    pred_state.spawn_timer += dt;
    if pred_state.spawn_timer > 15.0 && pred_state.items.is_empty() && flock.0.len() > 3 {
        pred_state.spawn_timer = 0.0;
        // Enter from a random screen edge
        let (x, y, vx, vy) = match rng.gen_range(0..4u32) {
            0 => (-half_w - 20.0, rng.gen_range(-half_h..half_h), 1.0, 0.0),
            1 => (half_w + 20.0, rng.gen_range(-half_h..half_h), -1.0, 0.0),
            2 => (rng.gen_range(-half_w..half_w), -half_h - 20.0, 0.0, 1.0),
            _ => (rng.gen_range(-half_w..half_w), half_h + 20.0, 0.0, -1.0),
        };
        pred_state.items.push(Predator {
            x,
            y,
            vx: vx * params.predator.speed,
            vy: vy * params.predator.speed,
            kills: 0,
            target_kills: 3,
            hunting: true,
            sprint_cooldown: rng.gen_range(1.0..3.0),
            sprint_remaining: 0.0,
        });
    }
}

fn sync_food(mut commands: Commands, food_state: Res<FoodState>, assets: Res<BoidAssets>) {
    // Food sprites are despawned each frame in step_boids; re-create here
    for (i, f) in food_state.items.iter().enumerate() {
        if !f.alive {
            continue;
        }
        commands.spawn((
            Mesh2d(assets.food_mesh.clone()),
            MeshMaterial2d(assets.food_material.clone()),
            Transform::from_translation(Vec3::new(f.x, f.y, 1.0)),
            FoodSprite(i),
        ));
    }
}

fn sync_predators(mut commands: Commands, pred_state: Res<PredatorState>, assets: Res<BoidAssets>) {
    // Predator sprites are despawned each frame in step_boids; re-create here
    for (i, p) in pred_state.items.iter().enumerate() {
        let angle = p.vy.atan2(p.vx);
        commands.spawn((
            Mesh2d(assets.predator_mesh.clone()),
            MeshMaterial2d(assets.predator_material.clone()),
            Transform::from_translation(Vec3::new(p.x, p.y, 2.0))
                .with_rotation(Quat::from_rotation_z(angle)),
            PredatorSprite(i),
        ));
    }
}

// ─── Background ─────────────────────────────────────────────────────────────

fn animate_bg(
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    nebula: Res<NebulaState>,
    time: Res<Time>,
    window: Query<&Window>,
    mut last_t: Local<f32>,
) {
    let t = time.elapsed_secs();
    if t - *last_t < 0.1 {
        return;
    }
    *last_t = t;

    let pixels = generate_nebula_pixels(nebula.seed, time.elapsed_secs() * NEBULA_SPEED);
    let size = (NEBULA_W * NEBULA_H * 4) as usize;
    if let Some(image) = images.get_mut(&nebula.image) {
        match &mut image.data {
            Some(data) if data.len() == size => data.copy_from_slice(&pixels),
            slot => *slot = Some(pixels),
        }
    }

    // Scale background mesh to cover the window
    if let Ok(window) = window.single() {
        let w = window.width() * 1.2;
        let h = window.height() * 1.2;
        if let Some(mesh) = meshes.get_mut(&nebula.bg_mesh) {
            *mesh = Rectangle::new(w, h).into();
        }
    }
}

fn generate_nebula_pixels(seed: f32, t: f32) -> Vec<u8> {
    use std::f32::consts::PI;

    let size = (NEBULA_W * NEBULA_H * 4) as usize;
    let mut pixels = vec![255u8; size];

    for y in 0..NEBULA_H {
        for x in 0..NEBULA_W {
            let px = x as f32 / NEBULA_W as f32 * 2.0 - 1.0;
            let py = y as f32 / NEBULA_H as f32 * 2.0 - 1.0;

            // Layered sine waves with seed offsets for unique patterns
            let s = seed;
            let r = ((px * 1.7 + (t * 0.3 + s).sin() * 0.8).sin() * 0.5
                + ((py * 2.3 + s * 0.7).sin() * PI + t * 0.2).sin() * 0.3
                + ((px * py * 3.0 + s * 1.3 + t * 0.15).sin()) * 0.2)
                * 0.5
                + 0.5;

            let g = ((py * 1.9 + (t * 0.25 + s * 0.5).sin() * 0.7).sin() * 0.5
                + ((px * 2.1 + s * 1.1).sin() * PI + t * 0.18).sin() * 0.3
                + (((px + py) * 2.5 + s * 0.9 + t * 0.12).sin()) * 0.2)
                * 0.5
                + 0.5;

            let b = (((px + py) * 1.5 + (t * 0.2 + s * 1.5).sin() * 0.9).sin() * 0.5
                + ((px * 1.8 - py * 1.3 + s * 0.3).sin() * PI + t * 0.22).sin() * 0.3
                + ((py * px * 2.8 + s * 2.0 + t * 0.1).sin()) * 0.2)
                * 0.5
                + 0.5;

            // Tint toward deep blue/purple
            let r = r * 0.3 + 0.05;
            let g = g * 0.25 + 0.08;
            let b = b * 0.5 + 0.2;

            let i = ((y * NEBULA_W + x) * 4) as usize;
            pixels[i] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[i + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[i + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            // alpha already 255
        }
    }

    pixels
}

// ─── UI ──────────────────────────────────────────────────────────────────────

fn ui(
    mut contexts: EguiContexts,
    mut params: ResMut<SimParams>,
    flock: Res<Flock>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mut style_done: Local<bool>,
    mut cached_stats: Local<Option<FlockStats>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;

    if !*style_done {
        apply_style(ctx);
        *style_done = true;
    }

    const ACCENT: egui::Color32 = egui::Color32::from_rgb(180, 130, 255);
    let hd = |s: &str| egui::RichText::new(s).monospace().strong().color(ACCENT);
    let lbl = |s: &str| egui::RichText::new(s).monospace();

    egui::Window::new(
        egui::RichText::new("// BIRBS")
            .monospace()
            .strong()
            .color(egui::Color32::WHITE),
    )
    .default_pos([10.0, 10.0])
    .resizable(false)
    .show(ctx, |ui| {
        // ── Flock ───────────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ FLOCK ]"),
            "Number of boids in the simulation. Changing this respawns all boids.",
        );
        let prev_count = params.count;
        ui.add(fat_slider(
            egui::Slider::new(&mut params.count, 10..=1000).text(lbl("COUNT")),
        ));
        if params.count != prev_count {
            params.needs_respawn = true;
        }

        ui.add_space(4.0);

        // ── Radii ───────────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ RADII ]"),
            "How far each boid looks for neighbors. Larger = more global flocking.",
        );
        radius_slider(
            ui,
            &mut params.boids.separation_radius,
            5.0..=100.0,
            &lbl("SEPARATION"),
            "Distance within which boids steer away from each other to avoid crowding.",
            ACCENT,
        );
        radius_slider(
            ui,
            &mut params.boids.alignment_radius,
            10.0..=200.0,
            &lbl("ALIGNMENT"),
            "Distance within which boids try to match their neighbors' heading.",
            ACCENT,
        );
        radius_slider(
            ui,
            &mut params.boids.cohesion_radius,
            10.0..=200.0,
            &lbl("COHESION"),
            "Distance within which boids steer toward the center of nearby neighbors.",
            ACCENT,
        );

        ui.add_space(4.0);

        // ── Weights ─────────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ WEIGHTS ]"),
            "Relative strength of each flocking rule. Higher = stronger influence.",
        );
        ui.add(fat_slider(
            pct_slider(&mut params.boids.separation_weight, 0.0..=5.0, 5.0).text(lbl("SEPARATION")),
        ))
        .on_hover_text("Strength of the repulsion force that keeps boids apart.");
        ui.add(fat_slider(
            pct_slider(&mut params.boids.alignment_weight, 0.0..=5.0, 5.0).text(lbl("ALIGNMENT")),
        ))
        .on_hover_text("Strength of the steering toward the average direction of nearby boids.");
        ui.add(fat_slider(
            pct_slider(&mut params.boids.cohesion_weight, 0.0..=5.0, 5.0).text(lbl("COHESION")),
        ))
        .on_hover_text("Strength of the pull toward the center of nearby boids.");
        ui.add(fat_slider(
            pct_slider(&mut params.boids.wander_weight, 0.0..=2.0, 2.0).text(lbl("WANDER")),
        ))
        .on_hover_text("Random drift perpendicular to heading. Prevents static blobs.");

        ui.add_space(4.0);

        // ── Perception ──────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ PERCEPTION ]"),
            "Visual field controls which neighbors a boid can see.",
        );
        ui.horizontal(|ui| {
            ui.add(fat_slider(
                egui::Slider::new(&mut params.boids.visual_field_cos, -1.0..=0.8)
                    .text(lbl("FOV"))
                    .step_by(0.05),
            ))
            .on_hover_text(
                "Cosine of half-angle. -1 = 360° vision, 0 = 180° forward, 0.7 = narrow cone.",
            );

            // Visual indicator: FOV cone
            let fov_half = params.boids.visual_field_cos.clamp(-1.0, 1.0).acos();
            let fov_size = egui::vec2(40.0, 40.0);
            let (resp, painter) = ui.allocate_painter(fov_size, egui::Sense::hover());
            let center = resp.rect.center();
            let r = 16.0;
            let dim = egui::Color32::from_rgba_premultiplied(80, 50, 160, 60);
            let steps = 32u32;
            for i in 0..steps {
                let a0 = -fov_half + (2.0 * fov_half) * i as f32 / steps as f32;
                let a1 = -fov_half + (2.0 * fov_half) * (i + 1) as f32 / steps as f32;
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        center,
                        center + egui::vec2(a0.cos() * r, -a0.sin() * r),
                        center + egui::vec2(a1.cos() * r, -a1.sin() * r),
                    ],
                    dim,
                    egui::Stroke::NONE,
                ));
            }
            let arc_pts: Vec<egui::Pos2> = (0..=steps)
                .map(|i| {
                    let a = -fov_half + (2.0 * fov_half) * i as f32 / steps as f32;
                    center + egui::vec2(a.cos() * r, -a.sin() * r)
                })
                .collect();
            for w in arc_pts.windows(2) {
                painter.line_segment([w[0], w[1]], egui::Stroke::new(1.5, ACCENT));
            }
            painter.line_segment(
                [center, center + egui::vec2(r, 0.0)],
                egui::Stroke::new(1.0, egui::Color32::WHITE),
            );
            let deg = (fov_half * 2.0).to_degrees();
            painter.text(
                center + egui::vec2(0.0, r + 4.0),
                egui::Align2::CENTER_TOP,
                format!("{deg:.0}°"),
                egui::FontId::monospace(9.0),
                ACCENT,
            );
        });

        ui.separator();

        // ── Speed ───────────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ SPEED ]"),
            "Velocity and force limits that shape how aggressively boids can maneuver.",
        );
        ui.add(fat_slider(
            egui::Slider::new(&mut params.boids.min_speed, 0.0..=200.0).text(lbl("MIN")),
        ))
        .on_hover_text("Boids are boosted to at least this speed so they never stall.");
        ui.add(fat_slider(
            egui::Slider::new(&mut params.boids.max_speed, 50.0..=500.0).text(lbl("MAX")),
        ))
        .on_hover_text("Hard upper limit on boid velocity.");
        ui.add(fat_slider(
            egui::Slider::new(&mut params.boids.max_force, 50.0..=1000.0).text(lbl("FORCE")),
        ))
        .on_hover_text(
            "Maximum steering acceleration per frame. Low = sluggish turns, high = snappy.",
        );

        ui.separator();

        // ── Boundary ────────────────────────────────────────────────────
        label_with_help(
            ui,
            &hd("[ BOUNDARY ]"),
            "Soft walls that push boids back toward the center of the window.",
        );
        ui.add(fat_slider(
            egui::Slider::new(&mut params.boids.boundary_margin, 20.0..=300.0).text(lbl("MARGIN")),
        ))
        .on_hover_text("Width of the turn-back zone at each edge of the window.");
        ui.add(fat_slider(
            egui::Slider::new(&mut params.boids.boundary_turn_factor, 50.0..=800.0)
                .text(lbl("TURN FORCE")),
        ))
        .on_hover_text("How strongly boids are pushed away from the edges.");

        ui.separator();

        ui.columns(3, |cols| {
            let btn = egui::RichText::new("▶ RESPAWN")
                .monospace()
                .strong()
                .color(egui::Color32::WHITE);
            if cols[0]
                .button(btn)
                .on_hover_text("Respawn all boids [R]")
                .clicked()
            {
                params.needs_respawn = true;
            }
            let rnd = egui::RichText::new("🎲 RANDOM")
                .monospace()
                .strong()
                .color(egui::Color32::WHITE);
            if cols[1]
                .button(rnd)
                .on_hover_text("Randomize all parameters")
                .clicked()
            {
                let mut rng = rand::thread_rng();
                params.boids.separation_radius = rng.gen_range(5.0..100.0);
                params.boids.alignment_radius = rng.gen_range(10.0..200.0);
                params.boids.cohesion_radius = rng.gen_range(10.0..200.0);
                params.boids.separation_weight = rng.gen_range(0.0..5.0);
                params.boids.alignment_weight = rng.gen_range(0.0..5.0);
                params.boids.cohesion_weight = rng.gen_range(0.0..5.0);
                params.boids.wander_weight = rng.gen_range(0.0..2.0);
                params.boids.visual_field_cos = rng.gen_range(-1.0..0.8);
                params.boids.min_speed = rng.gen_range(0.0..200.0);
                params.boids.max_speed = rng.gen_range(params.boids.min_speed.max(50.0)..500.0);
                params.boids.max_force = rng.gen_range(50.0..1000.0);
                params.boids.boundary_margin = rng.gen_range(20.0..300.0);
                params.boids.boundary_turn_factor = rng.gen_range(50.0..800.0);
                params.needs_respawn = true;
            }
            let redir = egui::RichText::new("↻ REDIRECT")
                .monospace()
                .strong()
                .color(egui::Color32::WHITE);
            if cols[2]
                .button(redir)
                .on_hover_text("Give each boid a random direction")
                .clicked()
            {
                params.needs_redirect = true;
            }
        });
    });

    let ctrl = keyboard.pressed(KeyCode::ControlLeft) || keyboard.pressed(KeyCode::ControlRight);
    if ctrl {
        // Recompute stats while held (cheap enough per-frame for ≤1000 boids)
        let s = boids_core::stats(&flock.0, params.boids.cohesion_radius);
        *cached_stats = Some(s);
    } else {
        *cached_stats = None;
    }

    if let Some(s) = cached_stats.as_ref() {
        egui::Window::new(
            egui::RichText::new("// STATS")
                .monospace()
                .strong()
                .color(egui::Color32::WHITE),
        )
        .default_pos([10.0, 550.0])
        .resizable(false)
        .show(ctx, |ui| {
            let row = |ui: &mut egui::Ui, label: &str, value: String| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label).monospace().color(ACCENT));
                    ui.label(egui::RichText::new(value).monospace());
                });
            };
            row(ui, "CLUSTERS   ", format!("{}", s.cluster_count));
            row(ui, "AVG SPEED  ", format!("{:.1}", s.avg_speed));
            row(ui, "MIN SPEED  ", format!("{:.1}", s.min_speed));
            row(ui, "MAX SPEED  ", format!("{:.1}", s.max_speed));
            row(ui, "AVG NEARBY ", format!("{:.1}", s.avg_neighbor_count));
            row(
                ui,
                "CENTROID   ",
                format!("({:.0}, {:.0})", s.centroid_x, s.centroid_y),
            );
            row(ui, "SPREAD     ", format!("{:.1}", s.spread));
        });
    }

    Ok(())
}

fn label_with_help(ui: &mut egui::Ui, text: &egui::RichText, help: &str) {
    ui.horizontal(|ui| {
        ui.label(text.clone());
        ui.weak("?").on_hover_text(help);
    });
}

fn radius_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    label: &egui::RichText,
    tooltip: &str,
    accent: egui::Color32,
) {
    let max = *range.end();
    let resp = ui
        .add(fat_slider(
            egui::Slider::new(value, range).text(label.clone()),
        ))
        .on_hover_text(tooltip);

    if resp.hovered() || resp.dragged() {
        // Draw a horizontal bar visualizing the radius length
        let max_bar_w = ui.available_width().min(200.0);
        let bar_w = (*value / max * max_bar_w).max(2.0);
        let bar_h = 4.0;
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(max_bar_w, bar_h + 4.0), egui::Sense::hover());
        let painter = ui.painter();
        // Background track
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(max_bar_w, bar_h)),
            0.0,
            egui::Color32::from_gray(40),
        );
        // Filled portion
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(bar_w, bar_h)),
            0.0,
            accent,
        );
        // Value label at end
        painter.text(
            rect.min + egui::vec2(bar_w + 4.0, -1.0),
            egui::Align2::LEFT_TOP,
            format!("{:.0}px", *value),
            egui::FontId::monospace(9.0),
            accent,
        );
    }
}

fn pct_slider<'a>(
    value: &'a mut f32,
    range: std::ops::RangeInclusive<f32>,
    max: f32,
) -> egui::Slider<'a> {
    egui::Slider::new(value, range)
        .step_by((max / 100.0) as f64)
        .custom_formatter(move |v, _| format!("{:.0}%", v / max as f64 * 100.0))
        .custom_parser(move |s| {
            s.trim_end_matches('%')
                .trim()
                .parse::<f64>()
                .ok()
                .map(|p| p / 100.0 * max as f64)
        })
}

fn fat_slider(s: egui::Slider) -> egui::Slider {
    s.handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.6 })
}

fn apply_style(ctx: &egui::Context) {
    use egui::{Color32, CornerRadius, FontId, Shadow, Stroke};

    let bg = Color32::from_rgb(15, 15, 15);
    let panel = Color32::from_rgb(22, 22, 22);
    let white = Color32::WHITE;
    let purple = Color32::from_rgb(180, 130, 255);
    let zero = CornerRadius::ZERO;
    let s2w = Stroke::new(2.0, white);
    let s2p = Stroke::new(2.0, purple);

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(white);
    v.window_fill = panel;
    v.panel_fill = bg;
    v.window_corner_radius = zero;
    v.window_stroke = s2w;
    v.popup_shadow = Shadow {
        offset: [0, 0],
        blur: 0,
        spread: 0,
        color: Color32::TRANSPARENT,
    };
    v.window_shadow = Shadow {
        offset: [4, 4],
        blur: 0,
        spread: 0,
        color: purple,
    };
    v.slider_trailing_fill = true;
    v.selection.bg_fill = Color32::from_rgb(100, 60, 180);
    v.selection.stroke = s2p;

    v.widgets.noninteractive.corner_radius = zero;
    v.widgets.noninteractive.bg_fill = panel;
    v.widgets.noninteractive.weak_bg_fill = panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_gray(55));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_gray(160));

    v.widgets.inactive.corner_radius = zero;
    v.widgets.inactive.bg_fill = Color32::from_gray(55);
    v.widgets.inactive.weak_bg_fill = Color32::from_gray(55);
    v.widgets.inactive.bg_stroke = s2w;
    v.widgets.inactive.fg_stroke = s2w;

    v.widgets.hovered.corner_radius = zero;
    v.widgets.hovered.bg_fill = Color32::from_rgb(38, 38, 38);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(38, 38, 38);
    v.widgets.hovered.bg_stroke = s2p;
    v.widgets.hovered.fg_stroke = s2p;

    v.widgets.active.corner_radius = zero;
    v.widgets.active.bg_fill = purple;
    v.widgets.active.weak_bg_fill = purple;
    v.widgets.active.bg_stroke = s2w;
    v.widgets.active.fg_stroke = Stroke::new(2.0, bg);

    v.widgets.open.corner_radius = zero;
    v.widgets.open.bg_fill = Color32::from_rgb(30, 30, 30);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(30, 30, 30);
    v.widgets.open.bg_stroke = s2p;
    v.widgets.open.fg_stroke = s2p;

    ctx.set_visuals(v);

    let mut s = (*ctx.style()).clone();
    s.override_font_id = Some(FontId::monospace(12.0));
    s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    s.spacing.button_padding = egui::vec2(12.0, 8.0);
    s.spacing.interact_size = egui::vec2(40.0, 28.0);
    s.spacing.slider_width = 160.0;
    ctx.set_style(s);
}
