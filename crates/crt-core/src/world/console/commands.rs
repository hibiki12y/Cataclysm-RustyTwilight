//! BN's terminal commands (`src/computer.h`) and what each does in CRT. Nothing
//! here needs the world.

use super::{laboratory::Station, Fixed, TerminalDenial};
use crate::{overmap::Overmap, Point};

/// What a command does.
pub(super) enum Effect {
    /// BN's `translate_radius`: doors of one kind around the survivor change.
    Doors {
        from: &'static str,
        to: &'static str,
        radius: u32,
    },
    /// Remove hostile `CONSOLE_DESPAWN` turrets in the survivor's sector, then
    /// change doors around the survivor (optionally consuming one `labpass`).
    DisarmDoors {
        from: &'static str,
        to: &'static str,
        radius: u32,
        labpass: bool,
    },
    /// Remove hostile `CONSOLE_DESPAWN` turrets in the survivor's sector, sound
    /// the alarm and open containment glass within radius 3.
    ReleaseDisarm,
    Toll,
    Research,
    Archive,
    Text(Fixed),
    Station(Station),
    Todo(Missing),
}

/// Why a command that BN has does not run here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Missing {
    /// Needs the revealed overmap.
    Maps,
    /// BN removes the turrets of the console before it opens the doors.
    Turrets,
    /// A game without residents, or an imported one, cannot place the center.
    RefugeeCenter,
    /// A step of a mission that CRT plays elsewhere.
    Mission,
    /// The other commands of the laboratories and bunkers.
    Laboratory,
    /// No command of BN.
    Unknown,
}

const fn doors(from: &'static str, to: &'static str, radius: u32) -> Effect {
    Effect::Doors { from, to, radius }
}

const LOCKED: &str = "t_door_metal_locked";
const CLOSED: &str = "t_door_metal_c";

const fn station(station: Station) -> Effect {
    Effect::Station(station)
}

const fn todo(why: Missing) -> Effect {
    Effect::Todo(why)
}

#[rustfmt::skip] // One line per entry, so that branches can change their own.
const COMMANDS: &[(&str, Effect)] = &[
    ("amigara_log", station(Station::AmigaraLog)),
    ("amigara_start", station(Station::AmigaraStart)),
    ("blood_anal", station(Station::BloodAnal)),
    ("cascade", station(Station::Cascade)),
    ("complete_disable_external_power", todo(Missing::Mission)),
    ("conveyor", station(Station::Conveyor)),
    ("data_anal", station(Station::DataAnal)),
    ("deactivate_shock_vent", todo(Missing::Laboratory)),
    ("disconnect", Effect::Text(Fixed::Disconnect)),
    ("download_software", todo(Missing::Mission)),
    ("elevator_on", todo(Missing::Laboratory)),
    ("emerg_mess", Effect::Text(Fixed::Emergency)),
    ("emerg_ref_center", station(Station::Refuge)),
    ("extract_rad_source", station(Station::ExtractRadSource)),
    ("geiger", todo(Missing::Laboratory)),
    ("irradiator", station(Station::Irradiator)),
    ("list_bionics", todo(Missing::Laboratory)),
    ("lock", doors(CLOSED, LOCKED, 8)),
    ("map_sewer", station(Station::MapSewer)),
    ("map_subway", station(Station::MapSubway)),
    ("maps", station(Station::Maps)),
    ("miss_disarm", station(Station::MissDisarm)),
    // BN leaves floor, not an open door.
    ("open", doors(LOCKED, "t_floor", 25)),
    ("open_disarm", Effect::DisarmDoors { from: LOCKED, to: "t_floor", radius: 25, labpass: false }),
    ("portal", todo(Missing::Laboratory)),
    ("radio_archive", Effect::Archive),
    ("release", station(Station::Release(25))),
    ("release_bionics", station(Station::Release(3))),
    ("release_disarm", Effect::ReleaseDisarm),
    ("repeater_mod", todo(Missing::Mission)),
    ("research", Effect::Research),
    ("sample", station(Station::Sample)),
    ("shutters", station(Station::Shutters)),
    ("sr1_mess", station(Station::Messages(&["sr1_mess"]))),
    ("sr2_mess", station(Station::Messages(&["sr2_mess"]))),
    ("sr3_mess", station(Station::Messages(&["sr3_mess"]))),
    ("sr4_mess", station(Station::Messages(&["sr4_mess"]))),
    ("srcf_1_mess", station(Station::Messages(&["scrf_1_mess"]))),
    ("srcf_2_mess", station(Station::Messages(&["scrf_2_1_mess", "scrf_2_2_mess"]))),
    ("srcf_3_mess", station(Station::Messages(&["scrf_3_mess"]))),
    ("srcf_elevator", station(Station::SrcfElevator)),
    ("srcf_seal", station(Station::SrcfSeal)),
    ("srcf_seal_order", station(Station::Messages(&["scrf_seal_order"]))),
    ("terminate", todo(Missing::Laboratory)),
    ("toll", Effect::Toll),
    ("tower_unresponsive", Effect::Text(Fixed::Tower)),
    ("unlock", doors(LOCKED, CLOSED, 8)),
    ("unlock_disarm", Effect::DisarmDoors { from: LOCKED, to: CLOSED, radius: 8, labpass: false }),
    ("unlock_labpass", Effect::DisarmDoors { from: LOCKED, to: CLOSED, radius: 8, labpass: true }),
];

pub(super) fn effect(action: &str) -> &'static Effect {
    const UNKNOWN: Effect = todo(Missing::Unknown);
    let row = COMMANDS.iter().find(|(name, _)| *name == action);
    row.map_or(&UNKNOWN, |(_, effect)| effect)
}

/// BN moves of a command: 30 for each, more for reading. `texts` says whether
/// there is a lab note to find.
pub(super) fn cost(effect: &Effect, texts: bool) -> u32 {
    match effect {
        Effect::Research if texts => 100,
        Effect::Archive => 330,
        Effect::Todo(_) => 0,
        Effect::Station(station) => station.cost(),
        _ => 30,
    }
}

/// A square that a door command reaches from `from`: the same 24x24 overmap
/// square and a Euclidean distance of `radius` at most.
pub(super) fn within(from: Point, to: Point, radius: u32) -> bool {
    let dx = u64::from(from.x.abs_diff(to.x));
    let dy = u64::from(from.y.abs_diff(to.y));
    Overmap::sector_of(from) == Overmap::sector_of(to)
        && dx * dx + dy * dy <= u64::from(radius) * u64::from(radius)
}

/// What of the survivor can keep a screen from being read.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Reader {
    pub riding: bool,
    pub illiterate: bool,
    pub blind: bool,
    pub farsighted: bool,
}

impl Reader {
    /// BN's order: the examine action refuses a rider before `use_computer`
    /// looks at the eyes.
    pub(super) fn denial(self) -> Option<TerminalDenial> {
        [
            (self.riding, TerminalDenial::Riding),
            (self.illiterate, TerminalDenial::Illiterate),
            (self.blind, TerminalDenial::Blind),
            (self.farsighted, TerminalDenial::Farsighted),
        ]
        .into_iter()
        .find_map(|(applies, denial)| applies.then_some(denial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// The first reason in BN's order names the refusal. Each one is dropped in
    /// turn, so the next one shows.
    #[test]
    fn the_reasons_to_refuse_a_survivor_have_an_order() {
        let mut reader = Reader {
            riding: true,
            illiterate: true,
            blind: true,
            farsighted: true,
        };
        assert_eq!(reader.denial(), Some(TerminalDenial::Riding));
        reader.riding = false;
        assert_eq!(reader.denial(), Some(TerminalDenial::Illiterate));
        reader.illiterate = false;
        assert_eq!(reader.denial(), Some(TerminalDenial::Blind));
        reader.blind = false;
        assert_eq!(reader.denial(), Some(TerminalDenial::Farsighted));
        reader.farsighted = false;
        assert_eq!(reader.denial(), None);
    }

    /// The table has every name of BN once, in order, so that no entry hides
    /// another one. BN's enum has 49 commands besides the null one.
    #[test]
    fn the_table_names_each_command_once() {
        assert_eq!(COMMANDS.len(), 49);
        assert!(COMMANDS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(matches!(effect("launch"), Effect::Todo(Missing::Unknown)));
    }

    /// The reach of BN is inclusive and Euclidean, and it ends at the border of
    /// the overmap square. Checked at the last square inside and the first out.
    #[test]
    fn a_door_is_in_reach_by_distance_and_square() {
        let at = p(0, 0);
        assert!(within(at, p(8, 0), 8) && within(at, p(6, 5), 8));
        assert!(!within(at, p(7, 4), 8) && !within(at, p(8, 1), 8));
        assert!(within(at, p(15, 20), 25) && !within(at, p(18, 18), 25));
        assert!(!within(p(23, 3), p(24, 3), 8));
    }
}
