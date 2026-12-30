//! The nine squares of advanced inventory, including adjacent parked areas.
//! A view is for reading one square only. Commands use its direction and the
//! original physical IDs, never coordinates supplied by the client.
use super::*;
use crate::controls::{direction_for_key, step_key};
use crt_core::{Direction, NearbyPlace, PlaceLoad};

pub(crate) struct Nearby<'w, 'data> {
    local: &'w World<'data>,
    places: Vec<NearbyPlace>,
    edges: Vec<(Direction, World<'data>)>,
}

fn square(world: &World, place: Place) -> Option<Point> {
    match place {
        Place::Bag => None,
        Place::Ground(at) => Some(at),
        Place::Hold { vehicle, part } => world.transfer_hold_square(vehicle, part),
    }
}

impl<'w, 'data> Nearby<'w, 'data> {
    /// Old batch records only named the active map, even on its last tile.
    pub(super) fn local(world: &'w World<'data>) -> Self {
        Self {
            local: world,
            places: world
                .transfer_places()
                .into_iter()
                .map(|place| NearbyPlace { edge: None, place })
                .collect(),
            edges: Vec::new(),
        }
    }

    /// Both panes, sorting and item details share one view per direction.
    pub(crate) fn new(world: &'w World<'data>) -> Self {
        let mut nearby = Self::local(world);
        nearby.places.retain(|p| {
            square(world, p.place).map_or(true, |at| !world.vehicle_wall(world.player(), at))
        });
        for dir in Direction::ALL {
            if world
                .player()
                .neighbor(dir)
                .is_some_and(|at| world.map().at(at).is_some())
            {
                continue;
            }
            let Some((view, at)) = world.neighbor_transfer_view(dir) else {
                continue;
            };
            nearby.places.extend(
                view.transfer_places()
                    .into_iter()
                    .filter(|&place| square(&view, place) == Some(at))
                    .map(|place| NearbyPlace {
                        edge: Some(dir),
                        place,
                    }),
            );
            nearby.edges.push((dir, view));
        }
        nearby
    }

    pub(crate) fn view(&self, at: NearbyPlace) -> &World<'data> {
        match at.edge {
            None => self.local,
            Some(dir) => {
                &self
                    .edges
                    .iter()
                    .find(|(d, _)| *d == dir)
                    .expect("a place from this inventory")
                    .1
            }
        }
    }

    fn square(&self, n: u8) -> Option<(Option<Direction>, &World<'data>, Point)> {
        if let Some(at) = keypad(self.local, n.into()).filter(|&p| self.local.map().at(p).is_some())
        {
            return Some((None, self.local, at));
        }
        let dir = direction_for_key(char::from(b'0' + n))?;
        let (_, view) = self.edges.iter().find(|(d, _)| *d == dir)?;
        Some((Some(dir), view, view.player()))
    }

    pub(crate) fn place(&self, area: Area) -> Option<NearbyPlace> {
        let found = match area {
            Area::Inventory => NearbyPlace {
                edge: None,
                place: Place::Bag,
            },
            Area::Around => return None,
            Area::Ground(n) | Area::Cargo(n) => {
                let (edge, view, at) = self.square(n)?;
                let place = if matches!(area, Area::Cargo(_)) {
                    hold_at(view, at)?
                } else {
                    Place::Ground(at)
                };
                NearbyPlace { edge, place }
            }
        };
        self.places.contains(&found).then_some(found)
    }

    pub(super) fn sources(&self, area: Area, opposite: Area) -> Vec<NearbyPlace> {
        if area == Area::Around {
            let excluded = self.place(opposite);
            self.places
                .iter()
                .copied()
                .filter(|p| p.place != Place::Bag && Some(*p) != excluded)
                .collect()
        } else {
            self.place(area).into_iter().collect()
        }
    }

    /// The total of a pane. Several squares together have no limit in BN.
    pub(crate) fn load(&self, area: Area, opposite: Area) -> PlaceLoad {
        let mut loads = self
            .sources(area, opposite)
            .into_iter()
            .map(|at| self.view(at).place_load(at.place));
        if area != Area::Around {
            return loads.next().unwrap_or_default();
        }
        loads.fold(PlaceLoad::default(), |sum, load| PlaceLoad {
            weight_mg: sum.weight_mg.saturating_add(load.weight_mg),
            volume_ml: sum.volume_ml.saturating_add(load.volume_ml),
            ..sum
        })
    }

    pub(crate) fn toggled(&self, area: Area) -> Option<Area> {
        let other = match area {
            Area::Ground(n) => Area::Cargo(n),
            Area::Cargo(n) => Area::Ground(n),
            _ => return None,
        };
        self.place(other).map(|_| other)
    }

    pub(super) fn select(&self, digit: u8, opposite: Area) -> Result<Area> {
        let ground = Area::Ground(digit);
        let cargo = Area::Cargo(digit);
        let Some((_, view, at)) = self.square(digit) else {
            return Err(said(cannot_put()));
        };
        match (self.place(ground), self.place(cargo)) {
            (None, None) => Err(said(cannot_put())),
            (None, _) => Ok(cargo),
            (_, None) => Ok(ground),
            _ if opposite == ground => Ok(cargo),
            _ if opposite == cargo => Ok(ground),
            _ if matches!(chosen_on(view, at)?, Place::Hold { .. }) => Ok(cargo),
            _ => Ok(ground),
        }
    }

    /// Preserve the source direction independently of the pane showing it.
    pub(super) fn area(&self, at: NearbyPlace) -> Option<Area> {
        if at.place == Place::Bag {
            return Some(Area::Inventory);
        }
        let n = match at.edge {
            Some(dir) => step_key(dir) as u8 - b'0',
            None => {
                let p = square(self.local, at.place)?;
                (1..=9).find(|&n| keypad(self.local, n.into()) == Some(p))?
            }
        };
        Some(if matches!(at.place, Place::Hold { .. }) {
            Area::Cargo(n)
        } else {
            Area::Ground(n)
        })
    }

    pub(crate) fn group(&self, row: u64) -> Result<(NearbyPlace, Vec<u64>)> {
        ensure!(row != 0 && row % 2 == 0, "choose an item");
        self.places
            .iter()
            .find_map(|&p| {
                let w = self.view(p);
                w.place_groups(p.place)
                    .into_iter()
                    .find(|ids| ids[0] == row / 2)
                    .map(|ids| (p, ids))
            })
            .context("those items are gone")
    }
}
