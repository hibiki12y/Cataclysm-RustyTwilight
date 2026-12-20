//! A name is text while editing. Only its confirmed UTF-8 bytes belong in
//! the ASCII action history, where a literal R would restart the session.
use super::{MobilityMenu, Session};
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Monster, World};
use std::fmt::Write;

impl MobilityMenu {
    pub(crate) fn pet_target<'a, 'd>(&self, world: &'a World<'d>) -> Option<&'a Monster<'d>> {
        let dir = self.direction.filter(|&d| world.can_rename_pet(d))?;
        let at = world.player().neighbor(dir)?;
        world.monsters().iter().find(|m| m.position == at)
    }

    pub(super) fn valid_edit(&self, world: &World) -> bool {
        self.pet_name.as_deref().map_or(true, |name| {
            self.pet_target(world).is_some()
                && !name.contains('.')
                && World::valid_pet_name_input(name)
        })
    }

    /// Return true only on confirmation. Escape and an empty submission
    /// keep the previous name, selected direction and rope.
    pub(super) fn edit_name(&mut self, key: char) -> Result<bool> {
        let name = self.pet_name.as_mut().expect("editing a name");
        match key {
            '.' if !name.trim().is_empty() => return Ok(true),
            '.' | '\u{1b}' => self.pet_name = None,
            '\u{8}' => {
                name.pop();
            }
            ch => {
                name.push(ch);
                if !World::valid_pet_name_input(name) {
                    name.pop();
                    bail!("name exceeds 20 columns or contains a control character");
                }
            }
        }
        Ok(false)
    }

    pub(super) fn rename(&self, world: &mut World, history: &mut String) -> Result<()> {
        let name = self.pet_name.as_deref().context("enter a pet name first")?;
        world.rename_pet(self.direction.context("select a direction first")?, name)?;
        history.push('z');
        for byte in name.bytes() {
            write!(history, "{byte:02x}").expect("writing into a String");
        }
        Ok(())
    }
}

impl Session<'_> {
    /// Read a bounded payload before changing any state. Never dispatch a
    /// decoded byte as an action, even when the history is malformed.
    pub(in crate::controls) fn replay_pet_name(
        &mut self,
        keys: &mut impl Iterator<Item = (usize, char)>,
    ) -> Result<()> {
        let mut digits = String::new();
        loop {
            let (_, ch) = keys.next().context("unterminated pet name")?;
            if ch == '.' {
                break;
            }
            ensure!(
                digits.len() < 512 && matches!(ch, '0'..='9' | 'a'..='f'),
                "invalid pet name encoding"
            );
            digits.push(ch);
        }
        ensure!(digits.len() % 2 == 0, "incomplete pet name");
        let bytes = (0..digits.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&digits[i..i + 2], 16))
            .collect::<Result<Vec<_>, _>>()?;
        let name = String::from_utf8(bytes)?;
        ensure!(
            !name.trim().is_empty() && !name.contains('.') && World::valid_pet_name_input(&name),
            "invalid pet name"
        );
        self.key('n')?;
        self.mobility.pet_name = Some(name);
        self.key('.')
    }
}
