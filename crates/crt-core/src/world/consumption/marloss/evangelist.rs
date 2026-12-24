//! BN `data/json/lua/marloss_evangelists.lua`: what Tarius Indigo does when a
//! reply leads to one of the two force-feeding topics. A child of
//! [`super`] so that the berry runs the same rules as an eaten one.

use super::*;

const TAG: u64 = 0x7461_7269_7573_2121;
const FEED: &str = "TALK_MARLOSS_EVAN_TARIUS_MARLOSS_1b";
const REJECT: &str = "TALK_MARLOSS_EVAN_TARIUS_MARLOSS_1c";

impl World<'_> {
    /// BN `game.dialogue_functions[next topic]`, run after the effects of the
    /// reply and before the topic opens.
    pub(in crate::world) fn core_dialogue_callback(&mut self, topic: &str) {
        if !self.in_wave(gates::LUA_CORE_EVENTS_OTHERS) || (topic != FEED && topic != REJECT) {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut hash = Fingerprint::new();
        hash.record(&(seed, self.elapsed_moves, TAG))
            .expect("plain numbers");
        let mut rolls = Random(hash.finish());
        if topic == FEED {
            self.tarius_force_feed(&mut rolls);
        } else {
            self.tarius_rejection(&mut rolls);
        }
    }

    /// The use action of a fresh berry (BN `iuse::marloss`), with no food value.
    fn tarius_force_feed(&mut self, rolls: &mut Random) {
        if !self.has_mutation("MARLOSS_AVOID") && !self.has_mutation("THRESH_MYCUS") {
            self.marloss_common("MARLOSS", rolls);
        }
    }

    /// Unlike the rejection of an eaten berry this one keeps the cravings.
    fn tarius_rejection(&mut self, rolls: &mut Random) {
        self.marloss_note(MarlossNote::Rejected);
        if self.injuries.is_some() {
            let pain = self.injuries.as_ref().map_or(0, |h| i64::from(h.pain()));
            self.spell_pain(pain - 90);
            let damage = 40 + between(rolls, 0, 25) as i32;
            self.hurt_all(damage);
        }
        self.marloss_vomit();
        let sleep = 36_000u32.saturating_sub(self.intelligence() * 60);
        self.marloss_sleep(sleep);
        for (color, _) in COLORS {
            if self.has_mutation(color) {
                self.marloss_mutation(MarlossOp::Revoke(color.into()));
            }
        }
        self.marloss_mutation(MarlossOp::Grant("MARLOSS_AVOID".into()));
    }
}
