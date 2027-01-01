//! Which weapon a resident holds (npc::wield_better_weapon): the value of a
//! weapon by item::effective_dps and the choice among what they carry.
use crate::world::community::NpcGear;

/// NPCs compare weapons against three bodies of medium size: debug_mon_agile,
/// debug_mon_armored and debug_mon_mixed, as (dodge, armored).
pub(super) const BODIES: [(f64, bool); 3] = [(5.0, false), (0.0, true), (5.0, true)];
/// The armor of an armored body against bash, cut and bullets, and against
/// stabs (BN takes 80 percent of the cut armor).
pub(super) const ARMOR: [u32; 2] = [25, 20];

/// One weapon in the hands of one resident.
pub(super) struct Blow {
    pub accuracy: f64,
    pub cost: u32,
    pub reach: u8,
    pub polearm: bool,
    pub rapid: bool,
    /// Without and with the second chance of a clean hit.
    pub critical: [f64; 2],
    /// Damage after armor by body: (hit, critical) at full strength and at
    /// the 0.66 of a rapid strike.
    pub damage: [[(f64, f64); 2]; 3],
}

/// npc_ai::melee_value. Known styles are not counted.
pub(super) fn value(blow: &Blow) -> f64 {
    let mut value = BODIES
        .iter()
        .zip(blow.damage)
        .map(|(&(dodge, _), damage)| {
            crate::world::combat::effective_dps(
                blow.accuracy,
                dodge,
                blow.cost,
                blow.critical,
                damage,
                blow.rapid,
            )
        })
        .sum::<f64>()
        / BODIES.len() as f64;
    if blow.reach > 1 {
        let reach = f64::from(blow.reach).sqrt() as f32;
        value *= f64::from(1.0 + 0.5 * (reach - 1.0));
    }
    if blow.polearm {
        value *= 0.8;
    }
    value.max(0.0)
}

/// The best candidate at this distance, as (reach, value). The first is what
/// the resident holds; `None` keeps it.
pub(super) fn best(distance: u16, candidates: &[(u8, f64)]) -> Option<usize> {
    let mut best = 0;
    let mut highest = -1.0;
    for (i, &(reach, value)) in candidates.iter().enumerate() {
        if distance <= u16::from(reach) && value > highest {
            best = i;
            highest = value;
        }
    }
    (best != 0).then_some(best)
}

/// What a resident holds after a choice: the weapon and the carried items are
/// one pool. The result does not depend on the choices before.
pub(super) fn regrip(gear: &mut NpcGear, held: Option<u64>) {
    let mut pool: Vec<u64> = gear.weapon.iter().chain(&gear.carried).copied().collect();
    pool.sort_unstable();
    let index = held.and_then(|id| pool.iter().position(|&item| item == id));
    if held.is_some() && index.is_none() {
        return;
    }
    gear.weapon = index.map(|i| pool.remove(i));
    gear.carried = pool;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a candidate that reaches the foe counts, and it must be strictly
    /// better than those before it. Otherwise the held one stays.
    #[test]
    fn a_weapon_must_reach_and_be_better() {
        assert_eq!(best(1, &[(1, 3.0), (1, 0.5), (1, 3.0)]), None);
        assert_eq!(best(1, &[(1, 1.0), (1, 0.5), (1, 3.0)]), Some(2));
        assert_eq!(best(2, &[(1, 9.0), (1, 0.5), (2, 2.0)]), Some(2));
        assert_eq!(best(3, &[(1, 9.0), (1, 0.5), (2, 2.0)]), None);
        // The held weapon is too short, the hands are too: nothing changes.
        assert_eq!(best(2, &[(1, 3.0), (1, 0.5)]), None);
    }

    /// The pool keeps every item once, whatever order the changes came in.
    #[test]
    fn regripping_does_not_depend_on_the_way() {
        let start = NpcGear {
            weapon: Some(7),
            worn: vec![1],
            carried: vec![9, 3],
        };
        let mut direct = start.clone();
        regrip(&mut direct, Some(7));
        let mut around = start.clone();
        for held in [Some(3), None, Some(9), Some(7)] {
            regrip(&mut around, held);
        }
        assert_eq!(around, direct);
        assert_eq!(direct.carried, [3, 9]);
        let mut fists = start;
        regrip(&mut fists, None);
        assert_eq!((fists.weapon, fists.carried), (None, vec![3, 7, 9]));
    }
}
