/// Pure boids flocking simulation — no game-engine dependencies.
///
/// Coordinate space: arbitrary floating-point units.
/// The caller is responsible for mapping to screen coordinates.

/// Tunable parameters for the flocking algorithm.
#[derive(Clone, Debug)]
pub struct BoidsParams {
    pub separation_radius: f32,
    pub alignment_radius: f32,
    pub cohesion_radius: f32,
    pub separation_weight: f32,
    pub alignment_weight: f32,
    pub cohesion_weight: f32,
    pub max_speed: f32,
    pub min_speed: f32,
    pub max_force: f32,
    pub boundary_margin: f32,
    pub boundary_turn_factor: f32,
    /// Cosine of the half-angle of the visual field. 1.0 = forward only, -1.0 = full 360°.
    /// Boids ignore neighbors outside their field of view (except for separation).
    pub visual_field_cos: f32,
    /// Strength of random wander steering. Adds organic drift to prevent static blobs.
    pub wander_weight: f32,
}

impl Default for BoidsParams {
    fn default() -> Self {
        Self {
            separation_radius: 30.0,
            alignment_radius: 80.0,
            cohesion_radius: 80.0,
            separation_weight: 1.8,
            alignment_weight: 1.0,
            cohesion_weight: 1.0,
            max_speed: 250.0,
            min_speed: 80.0,
            max_force: 500.0,
            boundary_margin: 120.0,
            boundary_turn_factor: 400.0,
            visual_field_cos: -0.3, // ~107° half-angle (~214° total)
            wander_weight: 0.4,
        }
    }
}

/// A single boid with position and velocity.
#[derive(Clone, Debug)]
pub struct Boid {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
}

/// Axis-aligned rectangular boundary.
#[derive(Clone, Debug)]
pub struct Bounds {
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
}

// ─── Food ───────────────────────────────────────────────────────────────────

/// A piece of food that drifts slowly and attracts nearby boids.
#[derive(Clone, Debug)]
pub struct Food {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub alive: bool,
}

/// Tunable parameters for food behavior.
#[derive(Clone, Debug)]
pub struct FoodParams {
    /// How far boids can "smell" food.
    pub smell_radius: f32,
    /// Strength of attraction toward food.
    pub attraction_weight: f32,
    /// How close a boid must be to eat the food.
    pub eat_radius: f32,
    /// Drift speed of food items.
    pub drift_speed: f32,
}

impl Default for FoodParams {
    fn default() -> Self {
        Self {
            smell_radius: 150.0,
            attraction_weight: 1.5,
            eat_radius: 10.0,
            drift_speed: 15.0,
        }
    }
}

// ─── Predator ───────────────────────────────────────────────────────────────

/// A predator that enters, hunts boids, then leaves.
#[derive(Clone, Debug)]
pub struct Predator {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    /// Number of boids eaten so far.
    pub kills: u32,
    /// Target kill count before leaving.
    pub target_kills: u32,
    /// true = hunting, false = leaving the screen.
    pub hunting: bool,
    /// Time until sprint is available (counts down). 0 = ready.
    pub sprint_cooldown: f32,
    /// Remaining sprint duration. >0 = currently sprinting.
    pub sprint_remaining: f32,
}

/// Tunable parameters for predator behavior.
#[derive(Clone, Debug)]
pub struct PredatorParams {
    /// How far boids can sense a predator and flee.
    pub fear_radius: f32,
    /// Strength of the flee steering force.
    pub fear_weight: f32,
    /// Predator movement speed.
    pub speed: f32,
    /// How close the predator must be to eat a boid.
    pub catch_radius: f32,
    /// Speed multiplier during sprint.
    pub sprint_multiplier: f32,
    /// Duration of a sprint burst in seconds.
    pub sprint_duration: f32,
    /// Cooldown between sprints in seconds.
    pub sprint_cooldown: f32,
}

impl Default for PredatorParams {
    fn default() -> Self {
        Self {
            fear_radius: 200.0,
            fear_weight: 4.0,
            speed: 180.0,
            catch_radius: 15.0,
            sprint_multiplier: 1.4,
            sprint_duration: 0.5,
            sprint_cooldown: 4.0,
        }
    }
}

/// Emergent statistics computed from the current flock state.
#[derive(Clone, Debug, Default)]
pub struct FlockStats {
    pub avg_speed: f32,
    pub min_speed: f32,
    pub max_speed: f32,
    pub avg_neighbor_count: f32,
    pub cluster_count: usize,
    pub centroid_x: f32,
    pub centroid_y: f32,
    pub spread: f32,
}

/// Compute emergent statistics over the flock.
///
/// `neighbor_radius` controls what counts as "nearby" for the neighbor-count
/// and cluster metrics (typically `cohesion_radius` is a good choice).
pub fn stats(boids: &[Boid], neighbor_radius: f32) -> FlockStats {
    let n = boids.len();
    if n == 0 {
        return FlockStats::default();
    }

    let mut sum_speed = 0.0f32;
    let mut lo_speed = f32::MAX;
    let mut hi_speed = 0.0f32;
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;

    for b in boids {
        let s = (b.vx * b.vx + b.vy * b.vy).sqrt();
        sum_speed += s;
        lo_speed = lo_speed.min(s);
        hi_speed = hi_speed.max(s);
        cx += b.x;
        cy += b.y;
    }

    let nf = n as f32;
    cx /= nf;
    cy /= nf;

    let mut spread = 0.0f32;
    for b in boids {
        let dx = b.x - cx;
        let dy = b.y - cy;
        spread += (dx * dx + dy * dy).sqrt();
    }
    spread /= nf;

    // Neighbor count + cluster detection via simple flood-fill
    let r2 = neighbor_radius * neighbor_radius;
    let mut total_neighbors = 0u64;
    let mut visited = vec![false; n];
    let mut cluster_count = 0usize;

    for i in 0..n {
        if visited[i] {
            continue;
        }
        // Flood-fill one cluster
        cluster_count += 1;
        let mut stack = vec![i];
        while let Some(cur) = stack.pop() {
            if visited[cur] {
                continue;
            }
            visited[cur] = true;
            for j in 0..n {
                if visited[j] {
                    continue;
                }
                let dx = boids[cur].x - boids[j].x;
                let dy = boids[cur].y - boids[j].y;
                if dx * dx + dy * dy < r2 {
                    total_neighbors += 1;
                    stack.push(j);
                }
            }
        }
    }

    FlockStats {
        avg_speed: sum_speed / nf,
        min_speed: lo_speed,
        max_speed: hi_speed,
        avg_neighbor_count: total_neighbors as f32 / nf,
        cluster_count,
        centroid_x: cx,
        centroid_y: cy,
        spread,
    }
}

/// Monotonic frame counter used as entropy source for wander.
static FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Advance just the boid flocking simulation by `dt` seconds (no food/predators).
pub fn step(boids: &mut [Boid], params: &BoidsParams, bounds: &Bounds, dt: f32) {
    step_world(
        boids,
        params,
        &[],
        &FoodParams::default(),
        &mut [],
        &PredatorParams::default(),
        bounds,
        dt,
    );
}

/// Result of a world step — tells the caller what happened.
#[derive(Clone, Debug, Default)]
pub struct StepResult {
    /// Indices of boids that were eaten by predators this frame (sorted descending for safe removal).
    pub eaten_boid_indices: Vec<usize>,
    /// Indices of food items that were consumed this frame.
    pub eaten_food_indices: Vec<usize>,
}

/// Advance the full simulation: boids + food attraction + predator hunting.
pub fn step_world(
    boids: &mut [Boid],
    params: &BoidsParams,
    foods: &[Food],
    food_params: &FoodParams,
    predators: &mut [Predator],
    pred_params: &PredatorParams,
    bounds: &Bounds,
    dt: f32,
) -> StepResult {
    let mut result = StepResult::default();
    let len = boids.len();

    let frame = FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    // Collect accelerations (immutable borrow of boids).
    let accels: Vec<(f32, f32)> = (0..len)
        .map(|i| {
            let (mut ax, mut ay) = compute_acceleration(i, boids, params, bounds, frame);

            // Food attraction — steer toward nearest visible food
            let me = &boids[i];
            let smell_r2 = food_params.smell_radius * food_params.smell_radius;
            let mut best_d2 = f32::MAX;
            let mut best_fx = 0.0f32;
            let mut best_fy = 0.0f32;
            for f in foods {
                if !f.alive {
                    continue;
                }
                let dx = f.x - me.x;
                let dy = f.y - me.y;
                let d2 = dx * dx + dy * dy;
                if d2 < smell_r2 && d2 < best_d2 {
                    best_d2 = d2;
                    best_fx = dx;
                    best_fy = dy;
                }
            }
            if best_d2 < f32::MAX {
                let (sx, sy) = steer(
                    best_fx,
                    best_fy,
                    me.vx,
                    me.vy,
                    params.max_speed,
                    params.max_force,
                );
                ax += sx * food_params.attraction_weight;
                ay += sy * food_params.attraction_weight;
            }

            // Predator avoidance — flee from nearby predators
            for pred in predators.iter() {
                let dx = me.x - pred.x;
                let dy = me.y - pred.y;
                let d2 = dx * dx + dy * dy;
                let fear_r2 = pred_params.fear_radius * pred_params.fear_radius;
                if d2 < fear_r2 && d2 > 1e-8 {
                    let (sx, sy) = steer(dx, dy, me.vx, me.vy, params.max_speed, params.max_force);
                    ax += sx * pred_params.fear_weight;
                    ay += sy * pred_params.fear_weight;
                }
            }

            (ax, ay)
        })
        .collect();

    // Apply accelerations to boids
    for (boid, &(ax, ay)) in boids.iter_mut().zip(accels.iter()) {
        boid.vx += ax * dt;
        boid.vy += ay * dt;

        let speed = (boid.vx * boid.vx + boid.vy * boid.vy).sqrt();
        if speed > params.max_speed {
            boid.vx = boid.vx / speed * params.max_speed;
            boid.vy = boid.vy / speed * params.max_speed;
        } else if speed < params.min_speed && speed > 1e-6 {
            boid.vx = boid.vx / speed * params.min_speed;
            boid.vy = boid.vy / speed * params.min_speed;
        }

        boid.x += boid.vx * dt;
        boid.y += boid.vy * dt;
    }

    // Check food consumption (boid eats food on contact)
    let eat_r2 = food_params.eat_radius * food_params.eat_radius;
    for (fi, f) in foods.iter().enumerate() {
        if !f.alive {
            continue;
        }
        for boid in boids.iter() {
            let dx = boid.x - f.x;
            let dy = boid.y - f.y;
            if dx * dx + dy * dy < eat_r2 {
                result.eaten_food_indices.push(fi);
                break; // one boid eats it
            }
        }
    }

    // Update predators
    let catch_r2 = pred_params.catch_radius * pred_params.catch_radius;
    for pred in predators.iter_mut() {
        // Update sprint timers
        if pred.sprint_remaining > 0.0 {
            pred.sprint_remaining -= dt;
        } else if pred.sprint_cooldown > 0.0 {
            pred.sprint_cooldown -= dt;
        }

        if pred.hunting {
            // Chase nearest boid with pursuit prediction
            let mut best_d2 = f32::MAX;
            let mut best_i = 0usize;
            for (i, boid) in boids.iter().enumerate() {
                let dx = boid.x - pred.x;
                let dy = boid.y - pred.y;
                let d2 = dx * dx + dy * dy;
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_i = i;
                }
            }
            if best_d2 < f32::MAX {
                let target = &boids[best_i];
                let d = best_d2.sqrt().max(1e-6);

                // Trigger sprint when close enough to have a shot
                if pred.sprint_cooldown <= 0.0
                    && pred.sprint_remaining <= 0.0
                    && d < pred_params.fear_radius * 1.5
                {
                    pred.sprint_remaining = pred_params.sprint_duration;
                    pred.sprint_cooldown = pred_params.sprint_cooldown;
                }

                let speed = if pred.sprint_remaining > 0.0 {
                    pred_params.speed * pred_params.sprint_multiplier
                } else {
                    pred_params.speed
                };

                // Predict where the target will be based on closing time
                let closing_time = (d / speed).min(1.0);
                let aim_x = target.x + target.vx * closing_time - pred.x;
                let aim_y = target.y + target.vy * closing_time - pred.y;
                let aim_d = (aim_x * aim_x + aim_y * aim_y).sqrt().max(1e-6);
                pred.vx = aim_x / aim_d * speed;
                pred.vy = aim_y / aim_d * speed;

                // Check catch
                if best_d2 < catch_r2 {
                    pred.kills += 1;
                    result.eaten_boid_indices.push(best_i);
                    if pred.kills >= pred.target_kills {
                        pred.hunting = false;
                    }
                }
            }
        } else {
            // Leaving: head toward the nearest edge, but chase any boid roughly in that direction
            let exit_x = if pred.x >= 0.0 { 1.0f32 } else { -1.0 };
            let exit_y = if pred.y >= 0.0 { 1.0f32 } else { -1.0 };
            // Prefer the axis we're closer to the edge on
            let dx_edge = if pred.x >= 0.0 {
                bounds.max_x - pred.x
            } else {
                pred.x - bounds.min_x
            };
            let dy_edge = if pred.y >= 0.0 {
                bounds.max_y - pred.y
            } else {
                pred.y - bounds.min_y
            };
            let (mut dir_x, mut dir_y) = if dx_edge < dy_edge {
                (exit_x, 0.0)
            } else {
                (0.0, exit_y)
            };

            // Look for a boid roughly in the exit direction to chase on the way out
            let mut best_score = f32::MAX;
            let mut chase_dx = 0.0f32;
            let mut chase_dy = 0.0f32;
            for boid in boids.iter() {
                let bx = boid.x - pred.x;
                let by = boid.y - pred.y;
                let dot = bx * dir_x + by * dir_y;
                if dot > 0.0 {
                    // boid is ahead in exit direction
                    let d2 = bx * bx + by * by;
                    if d2 < best_score {
                        best_score = d2;
                        chase_dx = bx;
                        chase_dy = by;
                    }
                }
            }
            if best_score < f32::MAX {
                // Blend: mostly chase the boid, with a bias toward the exit
                let cd = (chase_dx * chase_dx + chase_dy * chase_dy).sqrt().max(1e-6);
                dir_x = chase_dx / cd * 0.7 + dir_x * 0.3;
                dir_y = chase_dy / cd * 0.7 + dir_y * 0.3;
            }
            let d = (dir_x * dir_x + dir_y * dir_y).sqrt().max(1e-6);
            pred.vx = dir_x / d * pred_params.speed * 1.3;
            pred.vy = dir_y / d * pred_params.speed * 1.3;
        }

        pred.x += pred.vx * dt;
        pred.y += pred.vy * dt;
    }

    // Sort eaten indices descending so caller can remove without index shift issues
    result.eaten_boid_indices.sort_unstable_by(|a, b| b.cmp(a));
    result.eaten_boid_indices.dedup();

    result
}

/// Compute a steering vector: desired velocity → subtract current → clamp to max_force.
fn steer(
    desired_x: f32,
    desired_y: f32,
    me_vx: f32,
    me_vy: f32,
    max_speed: f32,
    max_force: f32,
) -> (f32, f32) {
    let mag = (desired_x * desired_x + desired_y * desired_y).sqrt();
    if mag < 1e-6 {
        return (0.0, 0.0);
    }
    // Scale desired to max_speed, then subtract current velocity
    let sx = desired_x / mag * max_speed - me_vx;
    let sy = desired_y / mag * max_speed - me_vy;
    let s_mag = (sx * sx + sy * sy).sqrt();
    if s_mag > max_force {
        (sx / s_mag * max_force, sy / s_mag * max_force)
    } else {
        (sx, sy)
    }
}

/// Quick hash for deterministic per-boid-per-frame pseudo-random wander.
fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_mul(0x9E3779B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x45D9F3B);
    x ^= x >> 16;
    x
}

fn compute_acceleration(
    index: usize,
    boids: &[Boid],
    params: &BoidsParams,
    bounds: &Bounds,
    frame: u32,
) -> (f32, f32) {
    let me = &boids[index];

    // Forward direction for visual field test
    let my_speed = (me.vx * me.vx + me.vy * me.vy).sqrt();
    let (fwd_x, fwd_y) = if my_speed > 1e-6 {
        (me.vx / my_speed, me.vy / my_speed)
    } else {
        (1.0, 0.0)
    };

    let mut sep_x = 0.0f32;
    let mut sep_y = 0.0f32;
    let mut ali_vx = 0.0f32;
    let mut ali_vy = 0.0f32;
    let mut coh_x = 0.0f32;
    let mut coh_y = 0.0f32;
    let mut sep_count = 0u32;
    let mut ali_count = 0u32;
    let mut coh_count = 0u32;

    let sep_r2 = params.separation_radius * params.separation_radius;
    let ali_r2 = params.alignment_radius * params.alignment_radius;
    let coh_r2 = params.cohesion_radius * params.cohesion_radius;

    for (j, other) in boids.iter().enumerate() {
        if j == index {
            continue;
        }
        let dx = me.x - other.x;
        let dy = me.y - other.y;
        let d2 = dx * dx + dy * dy;

        // Separation always applies (you feel someone bump you from behind)
        if d2 < sep_r2 && d2 > 1e-8 {
            let d = d2.sqrt();
            sep_x += dx / (d * d);
            sep_y += dy / (d * d);
            sep_count += 1;
        }

        // Visual field check for alignment and cohesion:
        // dot(forward, toward_neighbor) > threshold means neighbor is visible
        let d = d2.sqrt().max(1e-6);
        let dot = (-dx * fwd_x + -dy * fwd_y) / d; // toward other
        let visible = dot >= params.visual_field_cos;

        if visible && d2 < ali_r2 {
            ali_vx += other.vx;
            ali_vy += other.vy;
            ali_count += 1;
        }
        if visible && d2 < coh_r2 {
            coh_x += other.x;
            coh_y += other.y;
            coh_count += 1;
        }
    }

    let mut ax = 0.0f32;
    let mut ay = 0.0f32;

    // Separation — steer away from nearby boids
    if sep_count > 0 {
        let (sx, sy) = steer(
            sep_x / sep_count as f32,
            sep_y / sep_count as f32,
            me.vx,
            me.vy,
            params.max_speed,
            params.max_force,
        );
        ax += sx * params.separation_weight;
        ay += sy * params.separation_weight;
    }

    // Alignment — steer toward average heading of neighbors
    if ali_count > 0 {
        let (sx, sy) = steer(
            ali_vx / ali_count as f32,
            ali_vy / ali_count as f32,
            me.vx,
            me.vy,
            params.max_speed,
            params.max_force,
        );
        ax += sx * params.alignment_weight;
        ay += sy * params.alignment_weight;
    }

    // Cohesion — steer toward average position of neighbors
    if coh_count > 0 {
        let (sx, sy) = steer(
            coh_x / coh_count as f32 - me.x,
            coh_y / coh_count as f32 - me.y,
            me.vx,
            me.vy,
            params.max_speed,
            params.max_force,
        );
        ax += sx * params.cohesion_weight;
        ay += sy * params.cohesion_weight;
    }

    // Wander — deterministic pseudo-random drift perpendicular to heading
    if params.wander_weight > 0.0 {
        let h = hash_u32(index as u32 ^ frame.wrapping_mul(2654435761));
        let angle_offset = (h as f32 / u32::MAX as f32) * 2.0 - 1.0; // [-1, 1]
        // Perpendicular to forward direction, scaled by wander weight
        let wander_x = -fwd_y * angle_offset * params.max_force * params.wander_weight;
        let wander_y = fwd_x * angle_offset * params.max_force * params.wander_weight;
        ax += wander_x;
        ay += wander_y;
    }

    // Boundary avoidance — proportional turn force near edges
    let m = params.boundary_margin;
    let tf = params.boundary_turn_factor;
    let left = bounds.min_x + m;
    let right = bounds.max_x - m;
    let bottom = bounds.min_y + m;
    let top = bounds.max_y - m;
    if me.x < left {
        ax += tf * (left - me.x) / m;
    }
    if me.x > right {
        ax -= tf * (me.x - right) / m;
    }
    if me.y < bottom {
        ay += tf * (bottom - me.y) / m;
    }
    if me.y > top {
        ay -= tf * (me.y - top) / m;
    }

    // Clamp total acceleration
    let a_mag = (ax * ax + ay * ay).sqrt();
    if a_mag > params.max_force {
        ax = ax / a_mag * params.max_force;
        ay = ay / a_mag * params.max_force;
    }

    (ax, ay)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_bounds() -> Bounds {
        Bounds {
            min_x: -400.0,
            max_x: 400.0,
            min_y: -300.0,
            max_y: 300.0,
        }
    }

    #[test]
    fn empty_flock_does_not_panic() {
        let mut boids = vec![];
        step(
            &mut boids,
            &BoidsParams::default(),
            &default_bounds(),
            1.0 / 60.0,
        );
    }

    #[test]
    fn single_boid_maintains_min_speed() {
        let mut boids = vec![Boid {
            x: 0.0,
            y: 0.0,
            vx: 1.0,
            vy: 0.0,
        }];
        let params = BoidsParams::default();
        for _ in 0..100 {
            step(&mut boids, &params, &default_bounds(), 1.0 / 60.0);
        }
        let speed = (boids[0].vx * boids[0].vx + boids[0].vy * boids[0].vy).sqrt();
        assert!(
            speed >= params.min_speed - 0.1,
            "speed {speed} below min_speed"
        );
    }

    #[test]
    fn boids_stay_within_bounds_roughly() {
        let bounds = default_bounds();
        let params = BoidsParams::default();
        let mut boids: Vec<Boid> = (0..20)
            .map(|i| {
                let angle = i as f32 * 0.3;
                Boid {
                    x: angle.cos() * 100.0,
                    y: angle.sin() * 100.0,
                    vx: angle.sin() * 100.0,
                    vy: -angle.cos() * 100.0,
                }
            })
            .collect();

        for _ in 0..600 {
            step(&mut boids, &params, &bounds, 1.0 / 60.0);
        }

        // Allow some overshoot beyond boundary margin
        let slack = params.boundary_margin + 50.0;
        for b in &boids {
            assert!(
                b.x > bounds.min_x - slack && b.x < bounds.max_x + slack,
                "boid out of x bounds: {}",
                b.x
            );
            assert!(
                b.y > bounds.min_y - slack && b.y < bounds.max_y + slack,
                "boid out of y bounds: {}",
                b.y
            );
        }
    }
}
