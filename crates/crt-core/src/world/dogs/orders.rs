//! BN's pet and friendly-creature menus share renaming. Only creatures
//! with CAN_BE_ORDERED also accept individual combat orders.
use super::{Monster, World};
use crate::Direction;
use anyhow::{ensure, Context, Result};
use unicode_width::UnicodeWidthChar;

fn name_width(name: &str) -> Option<usize> {
    // string_input_popup uses width(20) as the limit in display cells.
    // Bound the encoded size as well for long runs of combining marks.
    if name.len() > 256 || name.contains(char::is_control) {
        return None;
    }
    let width = name
        .chars()
        .filter_map(UnicodeWidthChar::width)
        .sum::<usize>();
    (width <= 20).then_some(width)
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name_width(name).is_some_and(|width| width > 0)
}

impl Monster<'_> {
    /// A local name never changes the original BN record or a quest tag.
    pub fn pet_nickname(&self) -> Option<&str> {
        self.timers.nickname.as_deref()
    }

    fn companion_menu(&self) -> bool {
        if self.summon.is_some() || !self.friendly_animal() {
            return false;
        }
        // A payment or hacking prompt takes priority over mfriend_menu.
        self.definition.is_some_and(|d| {
            self.native
                .as_ref()
                .is_some_and(|n| n.evolution.is_some_and(|e| e.effect_pet))
                || !["RIDEABLE_MECH", "CARD_OVERRIDE", "PAY_BOT"]
                    .iter()
                    .any(|f| d.flags.contains(*f))
        })
    }

    pub(in crate::world) fn accepts_pet_orders(&self) -> bool {
        self.companion_menu()
            && self
                .definition
                .is_some_and(|d| d.flags.contains("CAN_BE_ORDERED"))
    }
}

impl World<'_> {
    /// The input buffer may be empty or still contain only whitespace.
    /// Committing the edit also requires a visible, non-blank name.
    pub fn valid_pet_name_input(name: &str) -> bool {
        name_width(name).is_some()
    }

    pub fn enable_native_pet_orders(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_leashes && !self.pet_orders,
            "pet orders require a new native campaign with leashes"
        );
        self.pet_orders = true;
        Ok(())
    }

    pub fn native_pet_orders_enabled(&self) -> bool {
        self.pet_orders
    }

    /// The UI can fall back to the species name when no personal name exists.
    /// Mission progress and the original reward still use their source names.
    pub fn pet_display_name<'m>(&'m self, m: &'m Monster<'_>) -> Option<&'m str> {
        m.pet_nickname()
            .or_else(|| self.mission_monster_name(m))
            .or_else(|| m.pet_name())
    }

    pub(super) fn order_target(&self, dir: Direction) -> Option<usize> {
        if !self.pet_orders {
            return None;
        }
        let i = self.adjacent_companion(dir)?;
        self.zombies[i].companion_menu().then_some(i)
    }

    pub fn can_rename_pet(&self, dir: Direction) -> bool {
        self.order_target(dir).is_some()
    }

    pub fn can_order_pet(&self, dir: Direction) -> bool {
        self.order_target(dir)
            .is_some_and(|i| self.zombies[i].accepts_pet_orders())
    }

    /// A cancelled or invalid edit leaves both the old name and the turn intact.
    pub fn rename_pet(&mut self, dir: Direction, name: &str) -> Result<()> {
        let index = self
            .order_target(dir)
            .context("no friendly creature to name")?;
        ensure!(valid_name(name), "invalid pet name");
        let actor = &self.zombies[index];
        let original = self
            .mission_monster_name(actor)
            .or_else(|| actor.pet_name());
        let nickname = (original != Some(name)).then(|| name.into());
        self.zombies[index].timers.nickname = nickname;
        Ok(())
    }

    /// Return the resulting docile effect. No whistle is sounded, and no
    /// other companion changes target or loses movement credit.
    pub fn toggle_pet_orders(&mut self, dir: Direction) -> Result<bool> {
        let index = self
            .order_target(dir)
            .context("no friendly creature to order")?;
        let actor = &mut self.zombies[index];
        ensure!(actor.accepts_pet_orders(), "creature cannot be ordered");
        actor.timers.docile = !actor.timers.docile;
        actor.last_seen = None;
        Ok(actor.timers.docile)
    }

    /// Use the same validation for active actors, parked floors and the
    /// timer record kept while an original quest cat is inside a carrier.
    pub(in crate::world) fn validate_pet_orders(&self, m: &Monster<'_>) -> Result<()> {
        if let Some(name) = m.pet_nickname() {
            ensure!(
                self.pet_orders
                    && m.companion_menu()
                    && valid_name(name)
                    && m.native.as_ref().and_then(|n| n.name.as_deref()) != Some(name)
                    && m.pet_name() != Some(name),
                "invalid saved pet name"
            );
        }
        ensure!(
            !m.is_docile()
                || self.rescue_dogs && m.responds_to_whistle()
                || self.pet_orders && m.accepts_pet_orders(),
            "invalid companion combat order"
        );
        Ok(())
    }
}
