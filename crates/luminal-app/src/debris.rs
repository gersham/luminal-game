//! Orbital debris. Dust, splinters and boulders come from the same seeded
//! families. Only their projection and the boulders' slow tumble change.
use super::*;
use luminal_core::{rng::Rng, world::terrain::DebrisField};

const STONE: Color32 = Color32::from_rgb(213, 172, 126);
const ICE: Color32 = Color32::from_rgb(169, 200, 213);

struct Fragment {
    pos: Vec2,
    size: f32,
    color: Color32,
    spin: f32,
    rim: [f32; 9],
}

pub(super) struct Cloud {
    field: DebrisField,
    dust: egui::TextureHandle,
    fragments: Vec<Fragment>,
}

const W: usize = 512;
const H: usize = 192;

// A soft splash in stream coordinates. Build these into a single texture
// once, rather than drawing hundreds of overlapping sprites each frame.
fn puff(density: &mut [f32], x: f64, y: f64, spread: f64, strength: f32) {
    let cx = (x as f32 + 1.) * W as f32 * 0.5;
    let cy = (y as f32 + 1.) * H as f32 * 0.5;
    let r = (spread as f32 * W as f32 * 0.5).max(1.);
    let ry = r * 0.44;
    for j in (cy - ry) as usize..((cy + ry).ceil() as usize).min(H) {
        let dy = (j as f32 - cy) / ry;
        for i in (cx - r) as usize..((cx + r).ceil() as usize).min(W) {
            let dx = (i as f32 - cx) / r;
            let falloff = (1. - dx * dx - dy * dy).max(0.);
            density[j * W + i] += strength * falloff.powi(3);
        }
    }
}

impl Cloud {
    fn new(ctx: &egui::Context, field: DebrisField) -> Self {
        let seed = field.center.x.to_bits() ^ field.center.y.to_bits().rotate_left(17);
        let mut rng = Rng::stream(seed, 0x4445_4252);
        let mut density = vec![0.; W * H];
        let mut fragments = Vec::new();
        // A few families carry most of the mass. Smaller breakups trail out
        // along the orbit, with occasional strays reaching the edges.
        for _ in 0..54 {
            let x = 1.88 * rng.uniform() - 0.94;
            let y = 0.38 * rng.gaussian();
            let spread = 0.045 + 0.13 * rng.uniform();
            let mass = rng.uniform();
            let ice = rng.uniform();
            puff(&mut density, x, y, spread * 2.2, 0.18);
            for _ in 0..(14. + 58. * mass) as usize {
                let s = x + spread * rng.gaussian();
                let t = y + spread * 1.25 * rng.gaussian();
                if s.abs() >= 1. || t.abs() >= 1. {
                    continue;
                }
                puff(&mut density, s, t, spread * rng.uniform() * 0.85, 0.30);
                let size = (0.22 + rng.uniform().powi(22) * (1. + 7. * mass)) as f32;
                let color = fx::mix(STONE, ICE, (ice * 0.65 + rng.uniform() * 0.35) as f32);
                fragments.push(Fragment {
                    pos: field.point(s, t),
                    size,
                    color: color.gamma_multiply(0.48 + 0.52 * rng.uniform() as f32),
                    spin: (rng.uniform() as f32 - 0.5) * 0.24,
                    rim: std::array::from_fn(|_| 0.60 + rng.uniform() as f32 * 0.55),
                });
            }
        }
        let pixels = density
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                let x = 2. * (i % W) as f32 / (W - 1) as f32 - 1.;
                let y = 2. * (i / W) as f32 / (H - 1) as f32 - 1.;
                let taper = (1. - x.powi(4)) * (1. - y * y);
                let grain = 0.70 + 0.60 * rng.uniform() as f32;
                fx::light(
                    fx::mix(STONE, ICE, 0.36 + y * 0.53),
                    (0.04 + 0.38 * d / (1. + 0.55 * d)) * taper * grain,
                )
            })
            .collect();
        let image = egui::ColorImage::new([W, H], pixels);
        let dust = ctx.load_texture("debris", image, egui::TextureOptions::LINEAR);
        Self {
            field,
            dust,
            fragments,
        }
    }

    fn draw(
        &self,
        painter: &egui::Painter,
        cam: &Camera,
        rect: Rect,
        radius: f32,
        wall: f64,
        labels: &mut Labels,
    ) {
        // At ship scale the plume extends far beyond the view. Fade its
        // texture out before individual texels grow into large squares.
        let haze = (1800. / radius).min(1.);
        let mut dust = egui::Mesh::with_texture(self.dust.id());
        let mut top = Pos2::new(rect.center().x, f32::INFINITY);
        // Subdivide along the arc so the falloff follows the simulation's
        // cross-sections. The ends taper to a point.
        for i in 0..=96 {
            let u = i as f32 / 96.;
            for v in [0., 1.] {
                let pos = self.field.point(2. * u as f64 - 1., 2. * v as f64 - 1.);
                let p = to_screen(cam, rect, pos);
                if p.y < top.y {
                    top = p;
                }
                dust.vertices.push(egui::epaint::Vertex {
                    pos: p,
                    uv: Pos2::new(u, v),
                    color: Color32::WHITE.gamma_multiply(haze),
                });
            }
            if i > 0 {
                let k = (i - 1) * 2;
                dust.add_triangle(k, k + 1, k + 2);
                dust.add_triangle(k + 1, k + 2, k + 3);
            }
        }
        if haze >= 0.01 {
            painter.add(Shape::mesh(dust));
        }

        let mut mesh = egui::Mesh::default();
        let scale = (radius / 230.).sqrt().min(3.);
        let bounds = rect.expand(32.);
        // Toward the star, with the map's inverted Y axis.
        let outward = self.field.center.normalized();
        let light = EVec2::new(-outward.x as f32, outward.y as f32);
        for shard in &self.fragments {
            let at = to_screen(cam, rect, shard.pos);
            if !bounds.contains(at) {
                continue;
            }
            let size = shard.size * scale;
            if size < 1.6 {
                let dim = (size * 1.3).min(0.85);
                if dim < 0.04 {
                    continue;
                }
                mesh.add_colored_rect(
                    Rect::from_center_size(at, EVec2::splat((1.6 * size).max(0.9))),
                    shard.color.gamma_multiply(dim),
                );
            } else {
                shard.draw(&mut mesh, at, size, light, wall);
            }
        }
        if !mesh.is_empty() {
            painter.add(Shape::mesh(mesh));
        }
        if radius > 32. && rect.contains(top) {
            labels.add(
                top - EVec2::new(20., 15.),
                "DEBRIS".into(),
                STONE.gamma_multiply(0.8),
            );
        }
    }
}

impl Fragment {
    fn draw(&self, mesh: &mut egui::Mesh, at: Pos2, size: f32, light: EVec2, wall: f64) {
        let turn = (wall * self.spin as f64).rem_euclid(std::f64::consts::TAU) as f32;
        let axis = EVec2::angled(turn + self.rim[0] * 8.);
        let ridge = at + axis * size * 0.16;
        let edge = |i: usize| {
            let dir = EVec2::angled(i as f32 * std::f32::consts::TAU / 9.);
            (axis * dir.x + axis.rot90() * (0.71 * dir.y)) * self.rim[i] * size
        };
        for i in 0..9 {
            let (a, b) = (edge(i), edge((i + 1) % 9));
            let face = (a + b).normalized().dot(light).max(0.);
            let lit = face * self.rim[(i + 3) % 9];
            let color = fx::mix(Color32::from_rgb(34, 30, 32), self.color, lit);
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(ridge, fx::mix(color, self.color, 0.19));
            mesh.colored_vertex(at + a, color);
            mesh.colored_vertex(at + b, color.gamma_multiply(0.84));
            mesh.add_triangle(base, base + 1, base + 2);
        }
    }
}

pub(super) fn draw(
    cache: &mut Vec<Cloud>,
    fields: &[DebrisField],
    painter: &egui::Painter,
    cam: &Camera,
    rect: Rect,
    wall: f64,
    labels: &mut Labels,
) {
    for &field in fields {
        let radius = (field.radius / cam.km_per_px) as f32;
        if radius < 0.8
            || !radius.is_finite()
            || (field.center - cam.center).length()
                > field.radius + rect.size().length() as f64 * cam.km_per_px * 0.5
        {
            continue;
        }
        let i = cache
            .iter()
            .position(|c| c.field == field)
            .unwrap_or_else(|| {
                cache.push(Cloud::new(painter.ctx(), field));
                cache.len() - 1
            });
        cache[i].draw(painter, cam, rect, radius, wall, labels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_zoom_preserves_each_fragment_and_its_clutter_region() {
        let ctx = egui::Context::default();
        let field = DebrisField {
            center: Vec2::new(AU, -AU),
            radius: 0.2 * AU,
        };
        let mut cache = Vec::new();
        let mut positions = Vec::new();
        for radius in [20., 230., 5000., 50.] {
            let cam = Camera {
                center: field.center,
                km_per_px: field.radius / radius,
            };
            ctx.run_ui(Default::default(), |ui| {
                draw(
                    &mut cache,
                    &[field],
                    ui.painter(),
                    &cam,
                    ui.clip_rect(),
                    0.,
                    &mut Labels::default(),
                );
            })
            .textures_delta
            .clear();
            assert_eq!(cache.len(), 1);
            let current: Vec<_> = cache[0].fragments.iter().map(|f| f.pos).collect();
            assert!(!current.is_empty() && current.iter().all(|&p| field.contains(p)));
            if !positions.is_empty() {
                assert_eq!(positions, current);
            }
            positions = current;
        }
    }
}
