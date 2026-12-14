use bimbo_schema::{
    dist2, polygon_difference_cells, ring_signed_area, transform_point2, transform_point3, Aabb3,
    BimboModel, Curve2, Curve3, Entity, EntityId, MassForm, MemberRole, ModelIndex,
    OpeningPlacement, Placement2, Point2, Point3, Polygon2, RoofForm, SectionJustify, ShapeAsset,
    SolidPrim, EPS,
};

#[derive(Clone, Debug)]
pub struct Triangle {
    pub v0: Point3,
    pub v1: Point3,
    pub v2: Point3,
    pub entity_id: EntityId,
}

impl Triangle {
    fn aabb(&self) -> Aabb3 {
        Aabb3 {
            min: [
                self.v0[0].min(self.v1[0]).min(self.v2[0]),
                self.v0[1].min(self.v1[1]).min(self.v2[1]),
                self.v0[2].min(self.v1[2]).min(self.v2[2]),
            ],
            max: [
                self.v0[0].max(self.v1[0]).max(self.v2[0]),
                self.v0[1].max(self.v1[1]).max(self.v2[1]),
                self.v0[2].max(self.v1[2]).max(self.v2[2]),
            ],
        }
    }

    fn centroid(&self) -> Point3 {
        [
            (self.v0[0] + self.v1[0] + self.v2[0]) / 3.0,
            (self.v0[1] + self.v1[1] + self.v2[1]) / 3.0,
            (self.v0[2] + self.v1[2] + self.v2[2]) / 3.0,
        ]
    }
}

const STACK_SIZE: usize = 64;

enum Node {
    Leaf {
        aabb: Aabb3,
        start: usize,
        len: usize,
    },
    Internal {
        aabb: Aabb3,
        left: usize,
        right: usize,
    },
}

pub struct TriangleBvh {
    triangles: Vec<Triangle>,
    indices: Vec<usize>,
    nodes: Vec<Node>,
}

impl TriangleBvh {
    pub fn build(triangles: Vec<Triangle>) -> Self {
        let mut indices: Vec<usize> = (0..triangles.len()).collect();
        let mut nodes = Vec::new();
        if !indices.is_empty() {
            build_node(&triangles, &mut indices, 0, triangles.len(), &mut nodes, 1);
        }
        Self {
            triangles,
            indices,
            nodes,
        }
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Return the closest occluder. Its identity must not depend on the
    /// order in which the BVH visits the two sides of a partition.
    pub fn any_hit(
        &self,
        origin: Point3,
        dir: Point3,
        t_min: f64,
        mut t_max: f64,
        ignore_entity_id: Option<&str>,
    ) -> Option<EntityId> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = [
            if dir[0].abs() > 1e-12 {
                1.0 / dir[0]
            } else {
                f64::INFINITY.copysign(dir[0])
            },
            if dir[1].abs() > 1e-12 {
                1.0 / dir[1]
            } else {
                f64::INFINITY.copysign(dir[1])
            },
            if dir[2].abs() > 1e-12 {
                1.0 / dir[2]
            } else {
                f64::INFINITY.copysign(dir[2])
            },
        ];
        let mut closest: Option<&str> = None;
        let mut stack = [0usize; STACK_SIZE];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let node_idx = stack[sp];
            match &self.nodes[node_idx] {
                Node::Leaf { aabb, start, len } => {
                    if !ray_aabb(origin, inv_dir, aabb, t_min, t_max) {
                        continue;
                    }
                    for &tri_idx in &self.indices[*start..(*start + *len)] {
                        let tri = &self.triangles[tri_idx];
                        if ignore_entity_id.is_some_and(|ig| ig == tri.entity_id) {
                            continue;
                        }
                        if let Some(t) = ray_triangle(origin, dir, tri, t_min, t_max) {
                            let id = tri.entity_id.as_str();
                            if t < t_max || closest.is_none_or(|old| id < old) {
                                closest = Some(id);
                                t_max = t;
                            }
                        }
                    }
                }
                Node::Internal { aabb, left, right } => {
                    if !ray_aabb(origin, inv_dir, aabb, t_min, t_max) {
                        continue;
                    }
                    stack[sp] = *right;
                    stack[sp + 1] = *left;
                    sp += 2;
                }
            }
        }
        closest.map(str::to_owned)
    }
}

fn union_aabb(a: &Aabb3, b: &Aabb3) -> Aabb3 {
    Aabb3 {
        min: [
            a.min[0].min(b.min[0]),
            a.min[1].min(b.min[1]),
            a.min[2].min(b.min[2]),
        ],
        max: [
            a.max[0].max(b.max[0]),
            a.max[1].max(b.max[1]),
            a.max[2].max(b.max[2]),
        ],
    }
}

fn build_node(
    triangles: &[Triangle],
    indices: &mut [usize],
    start: usize,
    end: usize,
    nodes: &mut Vec<Node>,
    depth: usize,
) -> usize {
    let mut aabb = triangles[indices[start]].aabb();
    for &idx in &indices[start + 1..end] {
        aabb = union_aabb(&aabb, &triangles[idx].aabb());
    }
    let len = end - start;
    let node_idx = nodes.len();
    // Bound the traversal stack even for a run of unequal splits.
    if len <= 8 || depth == STACK_SIZE {
        nodes.push(Node::Leaf { aabb, start, len });
        return node_idx;
    }

    let mid = start + split_triangles(triangles, &mut indices[start..end], &aabb);
    nodes.push(Node::Leaf {
        aabb,
        start,
        len: 0,
    });
    let left = build_node(triangles, indices, start, mid, nodes, depth + 1);
    let right = build_node(triangles, indices, mid, end, nodes, depth + 1);
    nodes[node_idx] = Node::Internal { aabb, left, right };
    node_idx
}

/// Long thin triangles around slab cutouts can span most of one axis.
/// Score the three midpoint splits by surface area weighted by triangle
/// count. Fall back to the median when none of the splits is balanced.
fn split_triangles(triangles: &[Triangle], indices: &mut [usize], bounds: &Aabb3) -> usize {
    let area = |bb: &Aabb3| {
        let [x, y, z] = sub3(bb.max, bb.min);
        x * y + y * z + z * x
    };
    let extent = sub3(bounds.max, bounds.min);
    let mut longest = 0;
    let mut best = None;
    for axis in 0..3 {
        if extent[axis] > extent[longest] {
            longest = axis;
        }
        let split = (bounds.min[axis] + bounds.max[axis]) * 0.5;
        let mut sides = [(0_usize, None); 2];
        for &idx in indices.iter() {
            let tri = &triangles[idx];
            let (n, side) = &mut sides[usize::from(tri.centroid()[axis] >= split)];
            *n += 1;
            let bb = tri.aabb();
            *side = Some(side.as_ref().map_or(bb, |prev| union_aabb(prev, &bb)));
        }
        let [(n, Some(left)), (m, Some(right))] = sides else {
            continue;
        };
        if n.min(m) * 4 < indices.len() {
            continue;
        }
        let cost = n as f64 * area(&left) + m as f64 * area(&right);
        if best.is_none_or(|(v, _, _)| cost < v) {
            best = Some((cost, axis, split));
        }
    }
    if let Some((_, axis, split)) = best {
        let mut pivot = 0;
        for i in 0..indices.len() {
            if triangles[indices[i]].centroid()[axis] < split {
                indices.swap(i, pivot);
                pivot += 1;
            }
        }
        pivot
    } else {
        let mid = indices.len() / 2;
        indices.select_nth_unstable_by(mid, |&a, &b| {
            triangles[a].centroid()[longest].total_cmp(&triangles[b].centroid()[longest])
        });
        mid
    }
}

fn ray_aabb(origin: Point3, inv_dir: Point3, aabb: &Aabb3, mut t_min: f64, mut t_max: f64) -> bool {
    for i in 0..3 {
        if inv_dir[i].is_infinite() {
            if origin[i] < aabb.min[i] || origin[i] > aabb.max[i] {
                return false;
            }
            continue;
        }
        let t0 = (aabb.min[i] - origin[i]) * inv_dir[i];
        let t1 = (aabb.max[i] - origin[i]) * inv_dir[i];
        let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        t_min = t_min.max(lo);
        t_max = t_max.min(hi);
        if t_max < t_min {
            return false;
        }
    }
    true
}

fn ray_triangle(
    origin: Point3,
    dir: Point3,
    tri: &Triangle,
    t_min: f64,
    t_max: f64,
) -> Option<f64> {
    let e1 = sub3(tri.v1, tri.v0);
    let e2 = sub3(tri.v2, tri.v0);
    let pvec = cross3(dir, e2);
    let det = dot3(e1, pvec);
    if det.abs() < 1e-10 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = sub3(origin, tri.v0);
    let u = dot3(tvec, pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = cross3(tvec, e1);
    let v = dot3(dir, qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot3(e2, qvec) * inv_det;
    (t >= t_min && t <= t_max).then_some(t)
}

pub fn build_occluder_bvh(model: &BimboModel, index: &ModelIndex<'_>) -> TriangleBvh {
    let mut tris = Vec::new();
    for entity_arc in model.entities.values() {
        let entity = entity_arc.as_ref();
        match entity {
            Entity::Wall(wall) => collect_wall_triangles(index, entity, wall, &mut tris),
            Entity::Slab(slab) => collect_slab_triangles(index, slab, &mut tris),
            Entity::Roof(roof) => collect_roof_triangles(index, roof, &mut tris),
            Entity::Column(col) => collect_column_triangles(index, entity, col, &mut tris),
            Entity::Member(mem) => collect_member_triangles(index, mem, &mut tris),
            Entity::Mass(mass) => collect_mass_triangles(index, mass, &mut tris),
            Entity::SiteElement(se) => collect_site_element_triangles(index, se, &mut tris),
            _ => {}
        }
    }
    TriangleBvh::build(tris)
}

fn storey_placement_for(index: &ModelIndex<'_>, entity_id: &str) -> Placement2 {
    if let Some(storey_id) = index.storey_of(entity_id) {
        return index
            .world_placement_of_storey(storey_id)
            .unwrap_or_default();
    }
    if let Some(section_id) = index.section_of(entity_id) {
        return index.world_placement_of_frame(section_id);
    }
    if let Some(bldg_id) = index.building_of(entity_id) {
        return index.world_placement_of_frame(bldg_id);
    }
    Placement2::default()
}

fn assembly_thickness(index: &ModelIndex<'_>, type_id: &str) -> f64 {
    match index.get(type_id) {
        Some(Entity::AssemblyType(asm)) => asm.total_thickness(),
        _ => 0.2,
    }
}

fn push_quad(
    tris: &mut Vec<Triangle>,
    entity_id: &str,
    a: Point3,
    b: Point3,
    c: Point3,
    d: Point3,
) {
    tris.push(Triangle {
        v0: a,
        v1: b,
        v2: c,
        entity_id: entity_id.to_owned(),
    });
    tris.push(Triangle {
        v0: a,
        v1: c,
        v2: d,
        entity_id: entity_id.to_owned(),
    });
}

#[allow(clippy::too_many_arguments)]
fn push_oriented_prism(
    tris: &mut Vec<Triangle>,
    entity_id: &str,
    origin: Point2,
    u: Point2,
    n: Point2,
    s0: f64,
    s1: f64,
    y0: f64,
    y1: f64,
    z0: f64,
    z1: f64,
) {
    let pt = |s: f64, y: f64, z: f64| -> Point3 {
        [
            origin[0] + u[0] * s + n[0] * y,
            origin[1] + u[1] * s + n[1] * y,
            z,
        ]
    };
    let p000 = pt(s0, y0, z0);
    let p100 = pt(s1, y0, z0);
    let p110 = pt(s1, y1, z0);
    let p010 = pt(s0, y1, z0);
    let p001 = pt(s0, y0, z1);
    let p101 = pt(s1, y0, z1);
    let p111 = pt(s1, y1, z1);
    let p011 = pt(s0, y1, z1);

    push_quad(tris, entity_id, p000, p010, p110, p100);
    push_quad(tris, entity_id, p001, p101, p111, p011);
    push_quad(tris, entity_id, p000, p100, p101, p001);
    push_quad(tris, entity_id, p110, p010, p011, p111);
    push_quad(tris, entity_id, p010, p000, p001, p011);
    push_quad(tris, entity_id, p100, p110, p111, p101);
}

fn collect_wall_triangles(
    index: &ModelIndex<'_>,
    wall_ent: &Entity,
    wall: &bimbo_schema::WallEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, wall.id.as_str());
    let thickness = assembly_thickness(index, &wall.type_id);
    let (y_min, y_max) = wall.cross_axis_span(thickness);
    let h = index.resolve_entity_height(wall_ent).unwrap_or(3.0);
    let z_min = placement.position[2] + wall.base_offset;
    let z_max = z_min + h;
    if h <= EPS || thickness <= EPS {
        return;
    }

    let openings: Vec<[f64; 4]> = index
        .openings_of(wall.id.as_str())
        .into_iter()
        .filter_map(|e| match e {
            Entity::Opening(op) => match op.placement {
                OpeningPlacement::Wall {
                    offset_along_axis,
                    sill_height,
                    width,
                    height,
                } => Some([
                    offset_along_axis,
                    offset_along_axis + width,
                    z_min + sill_height,
                    z_min + sill_height + height,
                ]),
                OpeningPlacement::Planar { .. } => None,
            },
            _ => None,
        })
        .collect();

    let poly_pts = match &wall.curve {
        Curve2::Line { start, end } => vec![*start, *end],
        other => other.sample_polyline(0.1),
    };
    let mut s_acc = 0.0;
    for win in poly_pts.windows(2) {
        let a = transform_point2(win[0], &placement);
        let b = transform_point2(win[1], &placement);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len <= EPS {
            continue;
        }
        let u = [dx / len, dy / len];
        let n = [-u[1], u[0]];
        let seg_s0 = s_acc;
        let seg_s1 = s_acc + len;
        s_acc = seg_s1;

        if openings.is_empty() {
            push_oriented_prism(
                tris, &wall.id, a, u, n, 0.0, len, y_min, y_max, z_min, z_max,
            );
            continue;
        }

        let mut s_cuts = vec![seg_s0, seg_s1];
        let mut z_cuts = vec![z_min, z_max];
        for op in &openings {
            if op[1] > seg_s0 + EPS && op[0] < seg_s1 - EPS {
                s_cuts.push(op[0].clamp(seg_s0, seg_s1));
                s_cuts.push(op[1].clamp(seg_s0, seg_s1));
                z_cuts.push(op[2].clamp(z_min, z_max));
                z_cuts.push(op[3].clamp(z_min, z_max));
            }
        }
        s_cuts.sort_by(f64::total_cmp);
        s_cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-5);
        z_cuts.sort_by(f64::total_cmp);
        z_cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-5);

        for sw in s_cuts.windows(2) {
            if sw[1] - sw[0] <= 1e-4 {
                continue;
            }
            let s_mid = 0.5 * (sw[0] + sw[1]);
            for zw in z_cuts.windows(2) {
                if zw[1] - zw[0] <= 1e-4 {
                    continue;
                }
                let z_mid = 0.5 * (zw[0] + zw[1]);
                let inside_opening = openings
                    .iter()
                    .any(|op| s_mid > op[0] && s_mid < op[1] && z_mid > op[2] && z_mid < op[3]);
                if !inside_opening {
                    push_oriented_prism(
                        tris,
                        &wall.id,
                        a,
                        u,
                        n,
                        sw[0] - seg_s0,
                        sw[1] - seg_s0,
                        y_min,
                        y_max,
                        zw[0],
                        zw[1],
                    );
                }
            }
        }
    }
}

fn collect_slab_triangles(
    index: &ModelIndex<'_>,
    slab: &bimbo_schema::SlabEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, slab.id.as_str());
    let t = assembly_thickness(index, &slab.type_id);
    let z1 = placement.position[2] + slab.elevation_offset;
    let z0 = z1 - t;
    let poly = slab.geometry.to_polygon(0.002);
    let mut cutters = index.shaft_cutters_for_slab(slab, None, 0.002);
    cutters.extend(crate::clash::planar_openings(index, &slab.id));
    // Cut the entire polygon before triangulation. Filtering triangle
    // centroids loses small shafts and can drop a whole floor.
    polygon_difference_cells(&poly, &cutters, |cell| {
        let ring = cell.map(|p| transform_point2(p, &placement));
        let at = |i: usize, z| [ring[i][0], ring[i][1], z];
        push_quad(tris, &slab.id, at(0, z1), at(1, z1), at(2, z1), at(3, z1));
        push_quad(tris, &slab.id, at(3, z0), at(2, z0), at(1, z0), at(0, z0));
        extrude_ring_walls(tris, &slab.id, &ring, z0, z1);
    });
}

fn collect_roof_triangles(
    index: &ModelIndex<'_>,
    roof: &bimbo_schema::RoofEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, roof.id.as_str());
    let t = assembly_thickness(index, &roof.type_id);
    let z_base = placement.position[2] + roof.elevation_offset;
    match &roof.form {
        RoofForm::Footprint { geometry, .. } => {
            let poly = geometry.to_polygon(0.1);
            let outer: Vec<Point2> = poly
                .outer
                .iter()
                .map(|p| transform_point2(*p, &placement))
                .collect();
            let holes: Vec<Vec<Point2>> = poly
                .holes
                .iter()
                .map(|h| h.iter().map(|p| transform_point2(*p, &placement)).collect())
                .collect();
            let wp = Polygon2 { outer, holes };
            for [a, b, c] in triangulate_polygon_2d(&wp) {
                tris.push(Triangle {
                    v0: [a[0], a[1], z_base + t],
                    v1: [b[0], b[1], z_base + t],
                    v2: [c[0], c[1], z_base + t],
                    entity_id: roof.id.clone(),
                });
                tris.push(Triangle {
                    v0: [a[0], a[1], z_base],
                    v1: [c[0], c[1], z_base],
                    v2: [b[0], b[1], z_base],
                    entity_id: roof.id.clone(),
                });
            }
            extrude_ring_walls(tris, &roof.id, &wp.outer, z_base, z_base + t);
        }
        RoofForm::Facets { planes } => {
            for f in planes {
                if f.vertices.len() < 3 {
                    continue;
                }
                let p0 = transform_point3(f.vertices[0], &placement);
                for w in f.vertices[1..].windows(2) {
                    tris.push(Triangle {
                        v0: p0,
                        v1: transform_point3(w[0], &placement),
                        v2: transform_point3(w[1], &placement),
                        entity_id: roof.id.clone(),
                    });
                }
            }
        }
        RoofForm::Freeform { shape } => {
            if let Some(bb) = shape.local_aabb() {
                let b_w = Aabb3 {
                    min: transform_point3(bb.min, &placement),
                    max: transform_point3(bb.max, &placement),
                };
                push_aabb_triangles(tris, &roof.id, &b_w);
            }
        }
    }
}

fn collect_column_triangles(
    index: &ModelIndex<'_>,
    col_ent: &Entity,
    col: &bimbo_schema::ColumnEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, col.id.as_str());
    let (hx, hy) = profile_half_extents(index, &col.type_id);
    let h = index.resolve_entity_height(col_ent).unwrap_or(3.0);
    let z0 = placement.position[2] + col.base_offset;
    let z1 = z0 + h;
    let p_w = transform_point2(col.base, &placement);
    let yaw = placement.rotation_z + col.rotation_z;
    let (sy, cy) = yaw.sin_cos();
    push_oriented_prism(
        tris,
        &col.id,
        p_w,
        [cy, sy],
        [-sy, cy],
        -hx,
        hx,
        -hy,
        hy,
        z0,
        z1,
    );
}

fn collect_member_triangles(
    index: &ModelIndex<'_>,
    mem: &bimbo_schema::MemberEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, mem.id.as_str());
    let (hx, hy) = profile_half_extents(index, &mem.type_id);
    let pts: Vec<Point3> = match &mem.curve {
        Curve3::Line { start, end } => vec![*start, *end],
        other => other.sample_polyline(0.25),
    }
    .into_iter()
    .map(|p| transform_point3(p, &placement))
    .collect();
    let justify_z = match mem.justify {
        SectionJustify::Top => -hy,
        SectionJustify::Bottom => hy,
        SectionJustify::Center => 0.0,
    };
    let _ = MemberRole::Beam;
    for pair in pts.windows(2) {
        push_3d_beam_triangles(tris, &mem.id, pair[0], pair[1], hx, hy, justify_z);
    }
}

fn collect_mass_triangles(
    index: &ModelIndex<'_>,
    mass: &bimbo_schema::MassEntity,
    tris: &mut Vec<Triangle>,
) {
    let placement = storey_placement_for(index, mass.id.as_str());
    match &mass.form {
        MassForm::Extruded {
            base,
            base_offset,
            height,
        } => {
            let poly = base.to_polygon(0.15);
            let outer: Vec<Point2> = poly
                .outer
                .iter()
                .map(|p| transform_point2(*p, &placement))
                .collect();
            let holes: Vec<Vec<Point2>> = poly
                .holes
                .iter()
                .map(|h| h.iter().map(|p| transform_point2(*p, &placement)).collect())
                .collect();
            let z0 = placement.position[2] + base_offset;
            let z1 = z0 + height;
            let wp = Polygon2 { outer, holes };
            for [a, b, c] in triangulate_polygon_2d(&wp) {
                tris.push(Triangle {
                    v0: [a[0], a[1], z1],
                    v1: [b[0], b[1], z1],
                    v2: [c[0], c[1], z1],
                    entity_id: mass.id.clone(),
                });
                tris.push(Triangle {
                    v0: [a[0], a[1], z0],
                    v1: [c[0], c[1], z0],
                    v2: [b[0], b[1], z0],
                    entity_id: mass.id.clone(),
                });
            }
            extrude_ring_walls(tris, &mass.id, &wp.outer, z0, z1);
        }
        MassForm::Lofted {
            base,
            top,
            base_offset,
            height,
        } => {
            let z0 = placement.position[2] + base_offset;
            let z1 = z0 + height;
            let b_outer: Vec<Point2> = base
                .outer
                .iter()
                .map(|p| transform_point2(*p, &placement))
                .collect();
            let t_outer: Vec<Point2> = top
                .outer
                .iter()
                .map(|p| transform_point2(*p, &placement))
                .collect();
            let b_wp = Polygon2 {
                outer: b_outer.clone(),
                holes: Vec::new(),
            };
            for [a, b, c] in triangulate_polygon_2d(&b_wp) {
                tris.push(Triangle {
                    v0: [a[0], a[1], z0],
                    v1: [c[0], c[1], z0],
                    v2: [b[0], b[1], z0],
                    entity_id: mass.id.clone(),
                });
            }
            let t_wp = Polygon2 {
                outer: t_outer.clone(),
                holes: Vec::new(),
            };
            for [a, b, c] in triangulate_polygon_2d(&t_wp) {
                tris.push(Triangle {
                    v0: [a[0], a[1], z1],
                    v1: [b[0], b[1], z1],
                    v2: [c[0], c[1], z1],
                    entity_id: mass.id.clone(),
                });
            }
            if b_outer.len() == t_outer.len() && !b_outer.is_empty() {
                let n = b_outer.len();
                for i in 0..n {
                    let j = (i + 1) % n;
                    push_quad(
                        tris,
                        &mass.id,
                        [b_outer[i][0], b_outer[i][1], z0],
                        [b_outer[j][0], b_outer[j][1], z0],
                        [t_outer[j][0], t_outer[j][1], z1],
                        [t_outer[i][0], t_outer[i][1], z1],
                    );
                }
            } else {
                extrude_ring_walls(tris, &mass.id, &b_outer, z0, z1);
            }
        }
        MassForm::Freeform {
            shape,
            placement: lp,
        } => {
            if let ShapeAsset::Primitives { items } = shape {
                for item in items {
                    if let SolidPrim::Box { min, max, .. } = item {
                        let b = Aabb3 {
                            min: transform_point3(
                                [
                                    min[0] + lp.position[0],
                                    min[1] + lp.position[1],
                                    min[2] + lp.position[2],
                                ],
                                &placement,
                            ),
                            max: transform_point3(
                                [
                                    max[0] + lp.position[0],
                                    max[1] + lp.position[1],
                                    max[2] + lp.position[2],
                                ],
                                &placement,
                            ),
                        };
                        push_aabb_triangles(tris, &mass.id, &b);
                    } else if let Some(bb) = item.local_aabb() {
                        push_aabb_triangles(tris, &mass.id, &bb);
                    }
                }
            } else if let Some(bb) = shape.local_aabb() {
                push_aabb_triangles(tris, &mass.id, &bb);
            }
        }
    }
}

fn collect_site_element_triangles(
    index: &ModelIndex<'_>,
    se: &bimbo_schema::SiteElementEntity,
    tris: &mut Vec<Triangle>,
) {
    if let Some(aabb) = index.world_aabb(&se.id) {
        if aabb.max[2] - aabb.min[2] >= 1.5 {
            push_aabb_triangles(tris, &se.id, &aabb);
        }
    }
}

fn push_aabb_triangles(tris: &mut Vec<Triangle>, entity_id: &str, aabb: &Aabb3) {
    let [x0, y0, z0] = [
        aabb.min[0].min(aabb.max[0]),
        aabb.min[1].min(aabb.max[1]),
        aabb.min[2].min(aabb.max[2]),
    ];
    let [x1, y1, z1] = [
        aabb.min[0].max(aabb.max[0]),
        aabb.min[1].max(aabb.max[1]),
        aabb.min[2].max(aabb.max[2]),
    ];
    push_oriented_prism(
        tris,
        entity_id,
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        x0,
        x1,
        y0,
        y1,
        z0,
        z1,
    );
}

fn push_3d_beam_triangles(
    tris: &mut Vec<Triangle>,
    entity_id: &str,
    a: Point3,
    b: Point3,
    hx: f64,
    hy: f64,
    justify_v: f64,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len <= EPS {
        return;
    }
    let t = [dx / len, dy / len, dz / len];
    let up_ref = if t[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = normalize3(cross3(t, up_ref));
    let v = normalize3(cross3(u, t));
    let pt = |base: Point3, su: f64, sv: f64| -> Point3 {
        let ov = sv + justify_v;
        [
            base[0] + u[0] * su + v[0] * ov,
            base[1] + u[1] * su + v[1] * ov,
            base[2] + u[2] * su + v[2] * ov,
        ]
    };
    let a00 = pt(a, -hx, -hy);
    let a10 = pt(a, hx, -hy);
    let a11 = pt(a, hx, hy);
    let a01 = pt(a, -hx, hy);
    let b00 = pt(b, -hx, -hy);
    let b10 = pt(b, hx, -hy);
    let b11 = pt(b, hx, hy);
    let b01 = pt(b, -hx, hy);

    push_quad(tris, entity_id, a00, a01, a11, a10);
    push_quad(tris, entity_id, b00, b10, b11, b01);
    push_quad(tris, entity_id, a00, b00, b01, a01);
    push_quad(tris, entity_id, a10, a11, b11, b10);
    push_quad(tris, entity_id, a00, a10, b10, b00);
    push_quad(tris, entity_id, a01, b01, b11, a11);
}

fn extrude_ring_walls(
    tris: &mut Vec<Triangle>,
    entity_id: &str,
    ring: &[Point2],
    z0: f64,
    z1: f64,
) {
    if ring.len() < 3 || (z1 - z0).abs() <= EPS {
        return;
    }
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        if dist2(a, b) <= EPS {
            continue;
        }
        push_quad(
            tris,
            entity_id,
            [a[0], a[1], z0],
            [b[0], b[1], z0],
            [b[0], b[1], z1],
            [a[0], a[1], z1],
        );
    }
}

fn profile_half_extents(index: &ModelIndex<'_>, type_id: &str) -> (f64, f64) {
    match index.get(type_id) {
        Some(Entity::ProfileType(pt)) => pt
            .profile
            .aabb2()
            .map(|b| (0.5 * (b.max[0] - b.min[0]), 0.5 * (b.max[1] - b.min[1])))
            .unwrap_or((0.15, 0.15)),
        _ => (0.15, 0.15),
    }
}

/// Pure-Rust 2D ear-clipping triangulator supporting polygon holes via bridging.
pub(crate) fn triangulate_polygon_2d(poly: &Polygon2) -> Vec<[Point2; 3]> {
    if poly.outer.len() < 3 {
        return Vec::new();
    }
    let mut ring = poly.outer.clone();
    if ring_signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    if !poly.holes.is_empty() {
        let mut holes: Vec<Vec<Point2>> = poly
            .holes
            .iter()
            .filter(|h| h.len() >= 3)
            .map(|h| {
                let mut hr = h.clone();
                if ring_signed_area(&hr) > 0.0 {
                    hr.reverse();
                }
                hr
            })
            .collect();
        holes.sort_by(|a, b| {
            let max_x = |r: &[Point2]| r.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
            max_x(b).total_cmp(&max_x(a))
        });
        for hole in holes {
            if let Some(merged) = bridge_hole(&ring, &hole) {
                ring = merged;
            }
        }
    }
    ear_clip(&ring)
}

fn bridge_hole(outer: &[Point2], hole: &[Point2]) -> Option<Vec<Point2>> {
    let (h_idx, &h_pt) = hole
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]))?;
    let mut best_o: Option<(usize, f64)> = None;
    for (i, &o_pt) in outer.iter().enumerate() {
        if o_pt[0] < h_pt[0] - EPS {
            continue;
        }
        let d = dist2(h_pt, o_pt);
        if best_o.is_none_or(|(_, bd)| d < bd) {
            best_o = Some((i, d));
        }
    }
    let o_idx = best_o.map(|(i, _)| i).or_else(|| {
        outer
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| dist2(h_pt, **a).total_cmp(&dist2(h_pt, **b)))
            .map(|(i, _)| i)
    })?;
    let mut out = Vec::with_capacity(outer.len() + hole.len() + 2);
    out.extend_from_slice(&outer[..=o_idx]);
    for k in 0..=hole.len() {
        out.push(hole[(h_idx + k) % hole.len()]);
    }
    out.push(outer[o_idx]);
    out.extend_from_slice(&outer[o_idx + 1..]);
    Some(out)
}

fn ear_clip(ring: &[Point2]) -> Vec<[Point2; 3]> {
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[ring[0], ring[1], ring[2]]];
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = 0usize;
    let max_iters = n * n + 8;

    while idx.len() > 3 && guard < max_iters {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = idx[(i + m - 1) % m];
            let curr = idx[i];
            let next = idx[(i + 1) % m];
            let a = ring[prev];
            let b = ring[curr];
            let c = ring[next];
            if cross2(a, b, c) <= 1e-11 {
                continue;
            }
            let any_inside = idx
                .iter()
                .any(|&k| k != prev && k != curr && k != next && point_in_tri_2d(ring[k], a, b, c));
            if !any_inside {
                tris.push([a, b, c]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        tris.push([ring[idx[0]], ring[idx[1]], ring[idx[2]]]);
    }
    tris
}

fn cross2(a: Point2, b: Point2, c: Point2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_in_tri_2d(p: Point2, a: Point2, b: Point2, c: Point2) -> bool {
    let c1 = cross2(a, b, p);
    let c2 = cross2(b, c, p);
    let c3 = cross2(c, a, p);
    c1 >= -1e-10 && c2 >= -1e-10 && c3 >= -1e-10
}

fn sub3(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: Point3) -> Point3 {
    let len = dot3(v, v).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}
