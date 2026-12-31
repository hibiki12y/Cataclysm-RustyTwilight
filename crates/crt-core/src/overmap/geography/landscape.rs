//! Natural terrain for the default BN region, before towns, roads and specials.

use super::{
    add, index, inside, noise::Noise, points, rng::Rng, Grid, Land, LandscapeRules, Pos, DIRS, SIZE,
};

/// The four kinds of neighbor used by BN's shore generator. A river center
/// is open water. A bridge still carries water underneath its roadway.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Water {
    Lake,
    Shore,
    Bank,
    Dry,
}

impl Water {
    pub(crate) fn neighbor(id: Option<&str>) -> Self {
        match super::sites::base(id.unwrap_or_default()) {
            // A cargo ship on the river carries both RIVER and LAKE.
            // Like the river center it has no submerged lake floors.
            "river_center" | "Cargoship1_0_0" | "Cargoship1_1_0" | "Cargoshipu_0_0"
            | "Cargoshipu_1_0" => Self::Lake,
            id => Self::surface(id),
        }
    }

    fn surface(id: &str) -> Self {
        match id {
            "lake_surface" | "lake_water_cube" | "lake_bed" | "cargo_ship_surface"
            | "lake_lab_surface" | "lake_dock_small" | "bandit_dock_2" => Self::Lake,
            id if id.starts_with("aircraft_carrier_") || id.starts_with("oil_platform_") => {
                Self::Lake
            }
            "lake_shore"
            | "lake_underwater_shore"
            | "cove_shoal"
            | "lake_shore_dock_small"
            | "bandit_dock_1"
            | "houseboat_dock" => Self::Shore,
            "river" | "bridge" | "bridge_under" | "bridgehead_ground" | "railroad_bridge"
            | "dam" | "dam_under" | "dam_center_under" | "damhead_ground" => Self::Bank,
            id if id.starts_with("river_") => Self::Bank,
            _ => Self::Dry,
        }
    }
    fn surface_for(id: &str, floating_lake: bool) -> Self {
        if floating_lake
            && matches!(
                id,
                "houseboat"
                    | "floating_cargo_ship_a"
                    | "floating_cargo_ship_b"
                    | "floating_cargo_ship_c"
                    | "kraken_lair"
            )
        {
            return Self::Lake;
        }
        Self::surface(id)
    }
}

/// Placing a dock or a buoy reserves its surface cell as a building.
/// The untouched floors below it still belong to the underlying lake.
pub(super) fn lake_column(grid: &Grid, [x, y]: Pos, z: i32) -> &'static str {
    let water = match grid.get([x, y]) {
        Land::Lake => Water::Lake,
        Land::Shore => Water::Shore,
        Land::Building => grid.tiles.get(&[x, y, 0]).map_or(Water::Dry, |id| {
            Water::surface_for(super::sites::base(id), grid.codex_w2_b2)
        }),
        _ => Water::Dry,
    };
    let depth = grid.landscape.lake_depth;
    match water {
        Water::Lake if z == depth => "lake_bed",
        Water::Lake if z < 0 && z > depth => "lake_water_cube",
        Water::Shore if z < 0 && z >= depth => "lake_underwater_shore",
        _ => "empty_rock",
    }
}

/// A bank is named for the land beside it. At an unexplored map boundary
/// the river continues into water. For a bend with four wet sides BN takes
/// the first exposed diagonal in northwest, northeast, southwest, southeast order.
pub(super) fn river_id(grid: &Grid, p: Pos) -> &'static str {
    let wet = |delta| {
        let q @ [x, y] = add(p, delta);
        !inside(q)
            || match grid.get(q) {
                Land::Bridge => true,
                Land::Building => {
                    Water::neighbor(grid.tiles.get(&[x, y, 0]).map(String::as_str)) != Water::Dry
                }
                other => other.water(),
            }
    };
    match DIRS.map(wet) {
        [true, true, true, true] => [
            ([-1, -1], "river_c_not_nw"),
            ([1, -1], "river_c_not_ne"),
            ([-1, 1], "river_c_not_sw"),
            ([1, 1], "river_c_not_se"),
        ]
        .into_iter()
        .find_map(|(d, id)| (!wet(d)).then_some(id))
        .unwrap_or("river_center"),
        [false, true, true, true] => "river_north",
        [true, false, true, true] => "river_east",
        [true, true, false, true] => "river_south",
        [true, true, true, false] => "river_west",
        [false, false, true, true] => "river_ne",
        [true, false, false, true] => "river_se",
        [true, true, false, false] => "river_sw",
        [false, true, true, false] => "river_nw",
        _ => "forest_water",
    }
}

pub(super) fn generate(grid: &mut Grid, rng: &mut Rng) {
    let rules = grid.landscape.clone();
    let noise = Noise::new(grid.seed);
    if rules.river_scale > 0.0 {
        let [start, end] = river_crossings(grid.seed, grid.om, rng);
        for crossing in [start, end] {
            for p in around(crossing) {
                if inside(p) {
                    grid.set(p, Land::River);
                }
            }
        }
        river(grid, rng, start, end);
    }
    if rules.noise_threshold_lake > 0.0 {
        let [x, y] = grid.abs([0, 0]);
        lakes(grid, rng, rules.lake_size_min, |[i, j]| {
            noise.lake(x + i, y + j) > rules.noise_threshold_lake
        });
    }
    if rules.noise_threshold_forest > 0.0 {
        for p in points() {
            if grid.get(p) == Land::Field {
                let [x, y] = grid.abs(p);
                let cover = noise.forest(x, y);
                if cover > rules.noise_threshold_forest_thick {
                    grid.set(p, Land::Thick);
                } else if cover > rules.noise_threshold_forest {
                    grid.set(p, Land::Forest);
                }
            }
        }
        swamps(grid, rng, &noise, &rules);
    }
}

fn around([x, y]: Pos) -> impl Iterator<Item = Pos> {
    (y - 1..=y + 1).flat_map(move |j| (x - 1..=x + 1).map(move |i| [i, j]))
}

fn distance(a: Pos, b: Pos) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// A north or west inlet and a south or east outlet. BN rolls both possible
/// offsets before picking the edge. Keep these draws on the overmap stream.
#[derive(Clone, Copy)]
struct Crossing {
    offset: Pos,
    axis: usize,
}

fn rolls(rng: &mut Rng) -> [Crossing; 2] {
    [(); 2].map(|_| Crossing {
        offset: [rng.int(10, SIZE - 11), rng.int(10, SIZE - 11)],
        axis: rng.index(2),
    })
}

/// A crossing must also exist when the next map is generated first. Each
/// diagonal of overmaps chooses which way to flow into the next diagonal.
/// The map nearer the origin diagonal owns the offset on each shared edge.
/// This keeps BN's original two rolls at (0,0) without generating neighbors.
fn river_crossings(seed: u64, om: Pos, rng: &mut Rng) -> [Pos; 2] {
    let local = rolls(rng);
    let choices = |at: Pos| {
        if at == om {
            local
        } else {
            rolls(&mut Rng::overmap(seed, at[0], at[1]))
        }
    };
    [0, 1].map(|side| {
        let upstream = om[0] + om[1] + side - 1;
        let owner_side = i32::from(upstream >= 0);
        let diagonal = upstream + 1 - owner_side;
        let axis = choices([0, diagonal])[owner_side as usize].axis;
        let mut owner = om;
        owner[1 - axis] += side - owner_side;
        let mut p = choices(owner)[owner_side as usize].offset;
        p[1 - axis] = side * (SIZE - 1);
        p
    })
}

/// Road exits avoid the exact three-tile river mouth and any possible lake
/// on either side of the edge, including noise patches too small to survive.
pub(super) fn water_at_border(seed: u64, om: Pos, [x, y]: Pos, rules: &LandscapeRules) -> bool {
    if rules.river_scale > 0.0 {
        let mut rng = Rng::overmap(seed, om[0], om[1]);
        if river_crossings(seed, om, &mut rng)
            .into_iter()
            .any(|p| distance(p, [x, y]) <= 1)
        {
            return true;
        }
    }
    rules.noise_threshold_lake > 0.0
        && Noise::new(seed).lake(om[0] * SIZE + x, om[1] * SIZE + y) > rules.noise_threshold_lake
}

/// Only the shared crossings can touch the border. Even a channel to a
/// nearby lake must not create an unpaired exit to the adjacent overmap.
fn brush(grid: &mut Grid, at: Pos) {
    for [x, y] in around(at) {
        if (1..SIZE - 1).contains(&x)
            && (1..SIZE - 1).contains(&y)
            && grid.get([x, y]) != Land::Lake
        {
            grid.set([x, y], Land::River);
        }
    }
}

fn river(grid: &mut Grid, rng: &mut Rng, mut at: Pos, end: Pos) {
    // The two noisy steps and the pull along each axis give BN its broad,
    // winding channels. Bound an unlucky walk, then finish the same channel.
    for _ in 0..SIZE * 32 {
        for v in &mut at {
            *v = (*v + rng.int(-1, 1)).clamp(0, SIZE - 1);
        }
        brush(grid, at);
        for axis in [0, 1] {
            let delta = end[axis] - at[axis];
            let other = end[1 - axis] - at[1 - axis];
            if delta != 0
                && (rng.int(0, SIZE * 6 / 5 - 1) < delta.abs()
                    || (rng.int(0, SIZE / 5 - 1) > delta.abs()
                        && rng.int(0, SIZE / 5 - 1) > other.abs()))
            {
                at[axis] += delta.signum();
            }
        }
        at[0] = (at[0] + rng.int(-1, 1)).max(0);
        if at[0] >= SIZE {
            at[0] = SIZE - 2;
        }
        at[1] = (at[1] + rng.int(-1, 1)).clamp(0, SIZE - 1);
        brush(grid, at);
        if at == end {
            return;
        }
    }
    while at != end {
        at[0] += (end[0] - at[0]).signum();
        at[1] += (end[1] - at[1]).signum();
        brush(grid, at);
    }
}

/// A component containing a local tile must reach the size cutoff before
/// it can leave this margin. Sample the margin only where a lake crosses it.
fn lakes(grid: &mut Grid, rng: &mut Rng, lake_min: i32, wet: impl Fn(Pos) -> bool) {
    let margin = lake_min.clamp(0, SIZE);
    let width = SIZE + 2 * margin;
    let slot = |[x, y]: Pos| ((y + margin) * width + x + margin) as usize;
    // Zero is unsampled, one is dry. A separate number for each lake keeps
    // diagonally touching patches distinct during the eight-neighbor test.
    let mut labels = vec![0u32; (width * width) as usize];
    let mut id = 1;
    let mut lake = Vec::new();
    for seed in x_major() {
        if labels[slot(seed)] != 0 {
            continue;
        }
        if !wet(seed) {
            labels[slot(seed)] = 1;
            continue;
        }
        id += 1;
        lake.clear();
        lake.push(seed);
        labels[slot(seed)] = id;
        let mut head = 0;
        while head < lake.len() {
            let at = lake[head];
            head += 1;
            for d in DIRS {
                let p = add(at, d);
                if !p.iter().all(|v| (-margin..SIZE + margin).contains(v)) {
                    continue;
                }
                let label = &mut labels[slot(p)];
                if *label == 0 {
                    *label = if wet(p) {
                        lake.push(p);
                        id
                    } else {
                        1
                    };
                }
            }
        }
        if lake.len() < lake_min.max(0) as usize {
            continue;
        }
        let mut north = seed;
        let mut south = seed;
        for &p in &lake {
            if p[1] < north[1] {
                north = p;
            }
            if p[1] >= south[1] {
                south = p;
            }
            if inside(p) {
                let shore = around(p).any(|q| labels[slot(q)] != id && grid.get(q) != Land::River);
                grid.set(p, if shore { Land::Shore } else { Land::Lake });
            }
        }
        for end in [north, south].into_iter().filter(|&p| inside(p)) {
            let nearest = x_major()
                .filter(|&p| grid.get(p) == Land::River)
                .min_by_key(|&p| distance(p, end));
            if let Some(start) = nearest {
                river(grid, rng, start, end);
            }
        }
    }
}

fn x_major() -> impl Iterator<Item = Pos> {
    (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| [x, y]))
}

/// Add each square floodplain with four corner updates. Two prefix sums
/// then give the same overlap counts as visiting every buffered tile.
fn floodplain(grid: &Grid, rng: &mut Rng, min_radius: i32, max_radius: i32) -> Vec<i32> {
    let lo = min_radius.min(max_radius);
    let hi = max_radius.max(lo);
    let mut counts = vec![0; (SIZE * SIZE) as usize];
    for [x, y] in x_major().filter(|&p| grid.get(p) == Land::River) {
        let radius = rng.int(lo, hi);
        let left = (x - radius).max(0);
        let top = (y - radius).max(0);
        let right = x + radius + 1;
        let bottom = y + radius + 1;
        counts[index([left, top])] += 1;
        if right < SIZE {
            counts[index([right, top])] -= 1;
        }
        if bottom < SIZE {
            counts[index([left, bottom])] -= 1;
            if right < SIZE {
                counts[index([right, bottom])] += 1;
            }
        }
    }
    for row in counts.chunks_mut(SIZE as usize) {
        for i in 1..row.len() {
            row[i] += row[i - 1];
        }
    }
    for i in SIZE as usize..counts.len() {
        counts[i] += counts[i - SIZE as usize];
    }
    counts
}

fn swamps(grid: &mut Grid, rng: &mut Rng, noise: &Noise, rules: &LandscapeRules) {
    let counts = floodplain(grid, rng, rules.floodplain_min, rules.floodplain_max);
    for p in x_major() {
        if grid.get(p).forest() {
            let count = counts[index(p)];
            let flooded = count > 0 && !rng.one_in(count);
            let [x, y] = grid.abs(p);
            let moisture = noise.floodplain(x, y);
            if moisture > rules.noise_threshold_swamp_isolated
                || (flooded && moisture > rules.noise_threshold_swamp_adjacent_water)
            {
                grid.set(p, Land::Swamp);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise every cardinal water mask, then fill all four diagonal
    /// gaps in the order BN chooses the exposed corner of an inside bend.
    #[test]
    fn river_banks_follow_water_on_all_eight_sides() {
        let mut grid = Grid::new(42, [0, 0]);
        let p = [60, 60];
        let tile = [60, 60, 0];
        grid.set(p, Land::River);
        let swamp = "forest_water";
        let ids = [
            swamp,
            swamp,
            swamp,
            "river_sw",
            swamp,
            swamp,
            "river_nw",
            "river_west",
            swamp,
            "river_se",
            swamp,
            "river_south",
            "river_ne",
            "river_east",
            "river_north",
            "river_c_not_nw",
        ];
        for (bits, expected) in ids.into_iter().enumerate() {
            for (side, d) in DIRS.into_iter().enumerate() {
                let wet = bits & (1 << side) != 0;
                grid.set(add(p, d), if wet { Land::River } else { Land::Field });
            }
            assert_eq!(grid.label(tile), expected, "{bits:04b}");
        }
        for (d, expected, land) in [
            ([-1, -1], "river_c_not_nw", Land::Lake),
            ([1, -1], "river_c_not_ne", Land::Bridge),
            ([-1, 1], "river_c_not_sw", Land::Shore),
            ([1, 1], "river_c_not_se", Land::River),
        ] {
            assert_eq!(grid.label(tile), expected);
            grid.set(add(p, d), land);
        }
        assert_eq!(grid.label(tile), "river_center");
        grid.put([61, 60, 0], "lake_shore_dock_small_east".into());
        assert_eq!(grid.label(tile), "river_center");
        grid.put([61, 60, 0], "bridge_road_east".into());
        assert_eq!(grid.label(tile), "river_east");
    }

    /// A river mouth must remain open toward the as-yet unseen map, even
    /// when the other bank runs underneath a bridge or into a lake.
    #[test]
    fn river_mouth_is_open_to_the_next_map() {
        let mut grid = Grid::new(42, [0, 0]);
        for p in around([30, 0]).filter(|&p| inside(p)) {
            grid.set(p, Land::River);
        }
        grid.set([31, 0], Land::Bridge);
        grid.put([29, 0, 0], "cargo_ship_surface".into());
        grid.put([30, 1, 0], "cove_shoal_south".into());
        assert_eq!(grid.label([30, 0, 0]), "river_center");
        grid.set([31, 0], Land::Road);
        assert_eq!(grid.label([30, 0, 0]), "river_east");
    }

    /// Independent generation must connect exactly one inlet and one outlet
    /// even when the shared edge is west or north of the world origin.
    #[test]
    fn river_mouths_agree_in_both_directions() {
        let ends = |[x, y]: Pos| river_crossings(42, [x, y], &mut Rng::overmap(42, x, y));
        assert_eq!(ends([0, 0]), [[130, 0], [179, 102]]);
        for x in -4..=4 {
            for y in -4..=4 {
                for (i, p) in ends([x, y]).into_iter().enumerate() {
                    let mut next = [x, y];
                    let mut opposite = p;
                    let axis = usize::from(p[1] == 0 || p[1] == SIZE - 1);
                    next[axis] += if i == 0 { -1 } else { 1 };
                    opposite[axis] = SIZE - 1 - p[axis];
                    assert_eq!(ends(next)[1 - i], opposite);
                    assert!(water_at_border(
                        42,
                        next,
                        opposite,
                        &LandscapeRules::default()
                    ));
                }
            }
        }
    }

    /// A lake may reach the minimum size only across the edge. A diagonal
    /// neighbor remains separate and must not make a small pond eligible.
    #[test]
    fn shared_lakes_and_small_ponds() {
        let mut grid = Grid::new(42, [0, 0]);
        lakes(&mut grid, &mut Rng::new(1), 20, |[x, y]| {
            ((-2..3).contains(&x) && (0..4).contains(&y))
                || ((3..22).contains(&x) && y == 4)
                || ((-19..=0).contains(&x) && y == 90)
        });
        assert_eq!(grid.get([0, 1]), Land::Lake);
        assert_eq!(grid.get([2, 1]), Land::Shore);
        assert_eq!(grid.get([3, 4]), Land::Field);
        assert_eq!(grid.get([0, 90]), Land::Shore);
        assert_eq!(grid.label([0, 1, -4]), "lake_water_cube");
        assert_eq!(grid.label([0, 1, -5]), "lake_bed");
        assert_eq!(grid.label([2, 1, -5]), "lake_underwater_shore");
    }

    /// A sunken ship only supplies its three lowest floors. Check the
    /// uninterrupted dive from its buoy, a dock on shore and a river ship.
    #[test]
    fn lake_specials_keep_water_above_their_authored_floors() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/overmap");
        let mut sites = super::super::sites::Sites::default();
        for file in [
            "overmap_terrain/overmap_terrain_waterbody.json",
            "overmap_special/specials.json",
        ] {
            let bytes = std::fs::read(root.join(file)).unwrap();
            for row in serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).unwrap() {
                sites.add(&row);
            }
        }
        let mut grid = Grid::new(42, [0, 0]);
        for y in 10..13 {
            grid.set([10, y], Land::Lake);
        }
        sites
            .plan("sunken_cargo_ship")
            .unwrap()
            .put(&mut grid, [10, 10], 0);
        assert_eq!(grid.label([10, 10, 0]), "cargo_ship_surface");
        for z in [-1, -2] {
            assert_eq!(grid.label([10, 10, z]), "lake_water_cube");
        }
        assert_eq!(grid.label([10, 10, -3]), "cargo_ship_2_a_east");
        assert_eq!(grid.label([10, 10, -5]), "cargo_ship_a_east");
        assert_eq!(grid.label([10, 10, -6]), "empty_rock");
        grid.put([11, 10, 0], "lake_shore_dock_small_east".into());
        assert_eq!(grid.label([11, 10, -5]), "lake_underwater_shore");
        grid.put([12, 10, 0], "Cargoshipu_0_0_west".into());
        assert_eq!(grid.label([12, 10, -1]), "empty_rock");
        grid.put([13, 10, 0], "lake_lab_surface".into());
        grid.put([13, 10, -4], "lake_bed_lab_entrance_roof_north".into());
        assert_eq!(grid.label([13, 10, -3]), "lake_water_cube");
        assert_eq!(grid.label([13, 10, -4]), "lake_bed_lab_entrance_roof_north");
    }

    /// Check every clipped square against the direct BN floodplain count,
    /// including overlapping radii along both corners of an overmap.
    #[test]
    fn floodplain_buffers_are_square_and_clipped() {
        let mut grid = Grid::new(42, [0, 0]);
        let rivers = [[0, 0], [1, 7], [100, 80], [179, 175], [179, 179]];
        for p in rivers {
            grid.set(p, Land::River);
        }
        let counts = floodplain(&grid, &mut Rng::new(654), 3, 15);
        let mut rng = Rng::new(654);
        let radii = rivers.map(|p| (p, rng.int(3, 15)));
        for p in points() {
            let expected = radii.iter().filter(|&&(q, r)| distance(p, q) <= r).count();
            assert_eq!(counts[index(p)], expected as i32, "{p:?}");
        }
    }

    /// A complete real-noise overmap must keep water out of woodland and
    /// leave no unplanned river exits for roads to discover after generation.
    #[test]
    fn default_region_uses_absolute_noise_and_shared_exits() {
        let mut grid = Grid::new(42, [0, 0]);
        generate(&mut grid, &mut Rng::overmap(42, 0, 0));
        let noise = Noise::new(42);
        for kind in [
            Land::Field,
            Land::Forest,
            Land::Thick,
            Land::Swamp,
            Land::River,
            Land::Lake,
            Land::Shore,
        ] {
            assert!(grid.land.contains(&kind), "{kind:?}");
        }
        for p @ [x, y] in points() {
            let kind = grid.get(p);
            if kind.forest() {
                assert!(noise.forest(x, y) > 0.2);
                if kind == Land::Swamp {
                    assert!(noise.floodplain(x, y) > 0.3);
                }
            }
            if kind.water() && p.iter().any(|v| *v == 0 || *v == SIZE - 1) {
                assert!(water_at_border(42, grid.om, p, &grid.landscape));
            }
        }
    }

    /// Desert region settings replace New England fields with desert, suppress
    /// rivers, raise lake and forest thresholds, and keep legacy saves unchanged.
    #[test]
    fn desert_region_settings_and_overlays_control_landscape_and_default_oter() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut sites = super::super::sites::Sites::default();
        for file in [
            "json/regional_map_settings.json",
            "mods/desert_region/desert_overmap_terrain.json",
            "mods/desert_region/desert_special_locations.json",
            "mods/desert_region/desert_regional_map_settings.json",
        ] {
            let bytes = std::fs::read(root.join(file)).unwrap();
            for row in serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).unwrap() {
                sites.add(&row);
            }
        }
        sites.add(&serde_json::json!({
            "type": "overmap_location",
            "id": "field",
            "terrains": ["field"]
        }));
        let rules = sites.landscape();
        assert_eq!(rules.default_oter, "desert");
        assert_eq!(rules.river_scale, 0.0);
        assert_eq!(rules.noise_threshold_lake, 0.5);
        assert_eq!(rules.lake_size_min, 10);
        assert_eq!(rules.lake_depth, -5);
        assert_eq!(rules.noise_threshold_forest, 0.5);
        assert_eq!(rules.noise_threshold_forest_thick, 0.55);
        assert!(!sites.matches_for(&["field".into()], Land::Field, false));
        assert!(sites.matches_for(&["field".into()], Land::Field, true));
        assert!(sites.matches_for(&["desert".into()], Land::Field, false));
        assert!(sites.matches_for(&["wilderness".into()], Land::Field, false));
        assert!(sites.matches_for(&["land".into()], Land::Field, false));

        let mut grid = Grid::with_landscape(42, [0, 0], rules.clone(), false);
        generate(&mut grid, &mut Rng::overmap(42, 0, 0));
        let noise = Noise::new(42);
        assert!(!grid.land.contains(&Land::River));
        assert!(!water_at_border(42, [0, 0], [130, 0], &rules));
        let mut deserts = 0usize;
        for p @ [x, y] in points() {
            match grid.get(p) {
                Land::Field => {
                    assert_eq!(grid.label([x, y, 0]), "desert");
                    deserts += 1;
                }
                Land::Forest => assert!(noise.forest(x, y) > 0.5),
                Land::Thick => assert!(noise.forest(x, y) > 0.55),
                Land::Lake | Land::Shore => assert!(noise.lake(x, y) > 0.5),
                _ => {}
            }
        }
        assert!(deserts > (SIZE * SIZE) as usize / 2);
        assert!(!grid
            .matching(&[crate::overmap::TerrainTarget {
                name: "desert".into(),
                matching: crate::overmap::OterMatch::Exact,
            }])
            .is_empty());

        // An overlay can change lake depth and disable lakes and forests outright.
        sites.add(&serde_json::json!({
            "type": "region_overlay",
            "regions": ["default"],
            "overmap_lake_settings": { "lake_depth": -7 }
        }));
        let mut deep = Grid::with_landscape(42, [0, 0], sites.landscape(), false);
        deep.set([10, 10], Land::Lake);
        assert_eq!(deep.label([10, 10, -6]), "lake_water_cube");
        assert_eq!(deep.label([10, 10, -7]), "lake_bed");
        assert_eq!(deep.label([10, 10, -8]), "empty_rock");

        sites.add(&serde_json::json!({
            "type": "region_overlay",
            "regions": ["all"],
            "overmap_lake_settings": { "noise_threshold_lake": 0.0 },
            "overmap_forest_settings": { "noise_threshold_forest": 0.0 }
        }));
        let mut barren = Grid::with_landscape(42, [0, 0], sites.landscape(), false);
        generate(&mut barren, &mut Rng::overmap(42, 0, 0));
        assert!(barren.land.iter().all(|&l| l == Land::Field));

        // Legacy saves ignore the new region landscape settings.
        let mut legacy = Grid::with_landscape(42, [0, 0], std::sync::Arc::default(), true);
        generate(&mut legacy, &mut Rng::overmap(42, 0, 0));
        let mut default_grid = Grid::new(42, [0, 0]);
        generate(&mut default_grid, &mut Rng::overmap(42, 0, 0));
        assert_eq!(legacy.land, default_grid.land);
        assert_eq!(legacy.label([0, 0, 0]), default_grid.label([0, 0, 0]));
    }

    /// Houseboats, floating cargo ships, and kraken lairs preserve lake water
    /// cubes (B1-B4) and lake bed (B5) beneath them when `codex_w2_b2` is set
    /// (`#466`), while pre-gate saves keep `empty_rock`.
    #[test]
    fn codex_466_floating_lake_buildings_keep_water_column() {
        for id in [
            "houseboat_east",
            "floating_cargo_ship_a_east",
            "floating_cargo_ship_b_north",
            "floating_cargo_ship_c_south",
            "kraken_lair_west",
        ] {
            let mut old = Grid::new(42, [0, 0]);
            old.put([20, 20, 0], id.into());
            for z in -5..=-1 {
                assert_eq!(old.label([20, 20, z]), "empty_rock", "{id} z={z}");
            }

            let mut new = Grid::new(42, [0, 0]);
            new.codex_w2_b2 = true;
            new.put([20, 20, 0], id.into());
            for z in -4..=-1 {
                assert_eq!(new.label([20, 20, z]), "lake_water_cube", "{id} z={z}");
            }
            assert_eq!(new.label([20, 20, -5]), "lake_bed", "{id} z=-5");
        }
    }
}
