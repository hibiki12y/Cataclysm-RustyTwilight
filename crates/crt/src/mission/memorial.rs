//! The memorial file of a dead survivor (BN `game::write_memorial_file`). It
//! goes into the directory that the launcher gave for exports. Its name comes
//! from what the survivor was and did, so the same death, loaded or replayed
//! again, writes no second file. The words are in `view::memorial`.

use std::{fs, io::Write as _, path::Path};

use anyhow::{Context, Result};
use crt_core::gates;

use crate::{
    controls::{Notice, Session},
    messages::Message,
    view::{marks::Tone, memorial},
};

/// FNV-1a. The name must not change between runs, builds or languages.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The facts that tell one death from another.
fn identity(session: &Session<'_>) -> String {
    let world = &session.mission.world;
    let data = world.map().catalog();
    let mut facts = format!("{} {:?}", world.elapsed_moves(), world.player());
    facts += &format!(
        " {} {:?} {} {:?} {:?}",
        world.seconds_played(),
        session.mission.calendar(),
        world.active_zone(),
        session.mission.survivor_name(),
        world.victory().map(|v| v.sacrificed),
    );
    facts += &format!(" {} {:?}", world.elevation(), world.training());
    if let Some(stats) = world.statistics() {
        for (id, n) in stats.kills() {
            facts += &format!(" {id} {n}");
        }
        for (name, n) in stats.people() {
            facts += &format!(" {name} {n}");
        }
    }
    for it in world.instances().filter(|it| it.position.is_none()) {
        let kind = data.item_definition(world.item_id(it.kind));
        let kind = kind.map_or("", |def| def.id.as_str());
        facts += &format!(" {} {kind} {}", it.id, it.count);
    }
    facts
}

fn write(path: &Path, text: &str) -> Result<()> {
    let part = path.with_extension("part");
    let mut file = fs::File::create(&part).context("could not create the memorial")?;
    file.write_all(text.as_bytes())
        .context("could not write the memorial")?;
    fs::rename(&part, path).context("could not keep the memorial")
}

impl Session<'_> {
    /// Keep the memorial of a survivor who has just died. It changes nothing
    /// that a save holds. A game without an export directory, such as a replay
    /// or a script, writes nothing.
    pub(crate) fn leave_memorial(&mut self) {
        let world = &self.mission.world;
        // A lesson game leaves no memorial among those of the campaigns.
        if world.hp() != 0
            || !world.in_wave(gates::MISC_SCORES_MEMORIAL)
            || self.mission.tutorial().is_some()
        {
            return;
        }
        let Some(dir) = self.export_dir().filter(|dir| dir.is_dir()) else {
            return;
        };
        let name = format!("memorial-{:016x}.txt", hash(&identity(self)));
        let path = dir.join(&name);
        if path.exists() {
            return;
        }
        let written = write(&path, &memorial::text(self, self.export_language()));
        self.notice = Some(Notice::Kept(if written.is_err() {
            Message::new(
                Tone::Warn,
                "추모 기록을 남기지 못했습니다.",
                "The memorial could not be written.",
            )
        } else {
            Message::new(
                Tone::Plain,
                &format!("추모 기록 저장: {name}"),
                &format!("Memorial saved: {name}"),
            )
        }));
    }
}

#[cfg(test)]
mod tests;
