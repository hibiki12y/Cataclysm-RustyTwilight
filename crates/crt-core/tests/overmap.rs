use std::collections::{HashSet, VecDeque};

use crt_core::overmap::{Landscape, Overmap, Site, REGION_SIZE};
use crt_core::{Direction, Point};

/// The generated road graph is closed at the edges, bidirectional and connects all buildings.
#[test]
fn every_landmark_is_connected_by_road() {
    use Direction::*;
    for seed in (0..256).chain([u64::MAX]) {
        let region = Overmap::new(seed);
        let start = Overmap::sector_of(region.landmark(Site::Shelter).unwrap());
        let mut visited = HashSet::new();
        let mut queue = VecDeque::from([start]);
        while let Some(point) = queue.pop_front() {
            if !visited.insert(point) {
                continue;
            }
            let sector = region.sector(point).unwrap();
            for (forward, back) in [(North, South), (East, West), (South, North), (West, East)] {
                if sector.road(forward) {
                    let next = point.neighbor(forward).unwrap();
                    assert!(
                        region.sector(next).unwrap().road(back),
                        "seed {seed} at {point:?}"
                    );
                    queue.push_back(next);
                }
            }
        }
        let mut bridges = 0;
        let mut buildings = 0;
        for y in 0..REGION_SIZE {
            for x in 0..REGION_SIZE {
                let p = Point { x, y };
                match region.sector(p).unwrap().landscape {
                    Landscape::Bridge => {
                        bridges += 1;
                        assert!(visited.contains(&p));
                    }
                    Landscape::Building(_) => {
                        buildings += 1;
                        assert!(visited.contains(&p), "seed {seed} at {p:?}");
                    }
                    Landscape::River => assert!(!visited.contains(&p)),
                    _ => {}
                }
            }
        }
        assert_eq!((bridges, buildings), (2, 6));
        for site in [Site::Shelter, Site::Depot, Site::Tower] {
            let pos = region.landmark(site).unwrap();
            assert_eq!(
                region.sector(Overmap::sector_of(pos)).unwrap().landscape,
                Landscape::Building(site)
            );
        }
    }
}
