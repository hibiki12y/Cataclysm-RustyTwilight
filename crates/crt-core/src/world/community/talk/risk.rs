//! What BN asks about before a reply is said (talk_response::get_consequences):
//! whether it can turn the resident hostile, or leave the player helpless.
use super::{effects::Effect, topics::Outcome, topics::Reply, Scene, DONE};

/// Effects after which BN asks "You'll be helpless!  Proceed?".
const HELPLESS: [&str; 3] = ["player_weapon_away", "player_weapon_drop", "start_mugging"];

/// What a reply can lead to. Between its outcomes hostile wins.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Risk {
    pub hostile: bool,
    pub helpless: bool,
}

/// One outcome, for a resident whose anger and limit of anger are these.
/// The limit is npc::hostile_anger_level with the fear before the reply.
fn of_outcome(out: &Outcome, anger: i64, limit: i64) -> Risk {
    // The loader writes insult_combat as "end the talk, then turn hostile".
    // BN starts that fight without a warning.
    let fights = out.effects.iter().enumerate().any(|(i, effect)| {
        matches!(effect, Effect::Hostile)
            && !(i > 0 && matches!(out.effects[i - 1], Effect::First(DONE)))
    });
    let angered = anger.saturating_add(out.opinion.anger.into()) >= limit;
    let helpless = out.effects.iter().any(
        |effect| matches!(effect, Effect::Unsupported(name) if HELPLESS.contains(&name.as_str())),
    );
    // BN asks by the anger first, then by the highest consequence of the
    // effects, and helpless ranks above hostile (dialogue.h).
    Risk {
        hostile: angered || fights && !helpless,
        helpless: helpless && !angered,
    }
}

/// The outcomes that can happen: success alone at a sure chance, failure alone
/// at none, else both.
fn of_reply(reply: &Reply, chance: Option<u8>, anger: i64, limit: i64) -> Risk {
    let success = (chance != Some(0)).then_some(&reply.success);
    let failure = matches!(chance, Some(0..=99)).then_some(&reply.failure);
    let found = success.into_iter().chain(failure);
    let risk = found.fold(Risk::default(), |sum, out| {
        let one = of_outcome(out, anger, limit);
        Risk {
            hostile: sum.hostile || one.hostile,
            helpless: sum.helpless || one.helpless,
        }
    });
    Risk {
        helpless: risk.helpless && !risk.hostile,
        ..risk
    }
}

impl Scene<'_, '_> {
    pub(super) fn risk(&self, reply: &Reply, chance: Option<u8>) -> Risk {
        let regard = self.regard();
        let limit = 20 + regard.fear - self.aggression();
        of_reply(reply, chance, regard.anger, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::community::talk::topics::Opinion;

    fn out(effects: Vec<Effect>, anger: i32) -> Outcome {
        Outcome {
            effects,
            opinion: Opinion {
                anger,
                ..Opinion::default()
            },
            ..Outcome::default()
        }
    }

    fn reply(success: Outcome, failure: Outcome) -> Reply {
        Reply {
            success,
            failure,
            ..Reply::plain("x".into(), DONE)
        }
    }

    const NONE: Risk = Risk {
        hostile: false,
        helpless: false,
    };
    const HOSTILE: Risk = Risk {
        hostile: true,
        helpless: false,
    };

    /// BN warns by the outcomes that the chance allows. Checked with replies
    /// made by hand: hostile effect, chance 100, 0 and between.
    #[test]
    fn the_chance_decides_which_outcomes_count() {
        let angry = || out(vec![Effect::Hostile], 0);
        let calm = || out(Vec::new(), 0);
        let limit = 20;
        assert_eq!(of_reply(&reply(angry(), calm()), None, 0, limit), HOSTILE);
        let fails = reply(calm(), angry());
        assert_eq!(of_reply(&fails, Some(100), 0, limit), NONE);
        assert_eq!(of_reply(&fails, Some(0), 0, limit), HOSTILE);
        assert_eq!(of_reply(&fails, Some(50), 0, limit), HOSTILE);
        assert_eq!(of_reply(&reply(angry(), calm()), Some(0), 0, limit), NONE);
    }

    /// insult_combat fights without a warning in BN, unless the anger of the
    /// reply reaches the limit by itself. 20 + fear - aggression is the limit.
    #[test]
    fn anger_and_insults_follow_bn() {
        let insult = |anger| out(vec![Effect::First(DONE), Effect::Hostile], anger);
        assert_eq!(of_outcome(&insult(0), 0, 20), NONE);
        assert_eq!(of_outcome(&insult(20), 0, 20), HOSTILE);
        assert_eq!(of_outcome(&out(Vec::new(), 19), 0, 20), NONE);
        assert_eq!(of_outcome(&out(Vec::new(), 20), 0, 20), HOSTILE);
        assert_eq!(of_outcome(&out(Vec::new(), 20), 0, 21), NONE);
        assert_eq!(of_outcome(&out(Vec::new(), 1), 19, 20), HOSTILE);
    }

    /// Weapon and mugging effects make the player helpless in BN. In one
    /// outcome that wins over the effect `hostile`, but not over the anger.
    #[test]
    fn helpless_effects_rank_above_the_hostile_effect() {
        let expected = Risk {
            hostile: false,
            helpless: true,
        };
        for name in ["player_weapon_away", "player_weapon_drop", "start_mugging"] {
            let effects = vec![Effect::Unsupported(name.into())];
            let helpless = out(effects.clone(), 0);
            assert_eq!(of_outcome(&helpless, 0, 20), expected, "{name}");
            let mut both = effects.clone();
            both.push(Effect::Hostile);
            assert_eq!(of_outcome(&out(both, 0), 0, 20), expected, "{name}");
            assert_eq!(of_outcome(&out(effects, 20), 0, 20), HOSTILE, "{name}");
            let fails = reply(helpless, out(vec![Effect::Hostile], 0));
            assert_eq!(of_reply(&fails, Some(50), 0, 20), HOSTILE, "{name}");
        }
        assert_eq!(of_outcome(&out(Vec::new(), 0), 0, 20), NONE);
    }
}
