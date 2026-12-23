//! How BN pays the charges of tools when a craft cannot pay all of them at its
//! start: `charges_for_starting` and `charges_for_continuing` in crafting.cpp.
//! `full` is the amount of the whole batch.
use super::{Component, Requirements};
use anyhow::{Context, Result};

/// The share that a start pays.
pub fn at_start(full: u32) -> u32 {
    full / 20 + full % 20
}

/// The share of each further twentieth of the work.
pub fn per_step(full: u32) -> u32 {
    full / 20
}

/// The tool groups of a whole batch with `amount` of each count, for a plan
/// of batch 1. A tool of which nothing is paid must still be there, so 0
/// becomes -1. Negative counts, which only ask for presence, are kept.
pub fn tools(
    requirements: &Requirements,
    batch: u16,
    amount: impl Fn(u32) -> u32,
) -> Result<Vec<Vec<Component>>> {
    requirements
        .tools
        .iter()
        .map(|group| {
            group
                .iter()
                .map(|tool| {
                    let mut tool = tool.clone();
                    if tool.count > 0 {
                        let full = (tool.count as u32)
                            .checked_mul(u32::from(batch))
                            .context("crafting count overflow")?;
                        tool.count = match amount(full) {
                            0 => -1,
                            n => i32::try_from(n)?,
                        };
                    }
                    Ok(tool)
                })
                .collect()
        })
        .collect()
}

/// The tool groups of a resumed job that owes: `can_continue_craft` of BN.
/// The selected tool comes first and must have the charges of the next
/// twentieth. A newly selected tool needs at least one charge.
pub fn reselect(
    requirements: &Requirements,
    batch: u16,
    selected: &[String],
) -> Result<Vec<Vec<Component>>> {
    let kept = tools(requirements, batch, per_step)?;
    let new = tools(requirements, batch, |full| per_step(full).max(1))?;
    Ok(kept
        .into_iter()
        .zip(new)
        .zip(selected)
        .map(|((kept, mut new), id)| {
            if let Some(old) = kept.into_iter().find(|tool| tool.id == *id) {
                new.insert(0, old);
            }
            new
        })
        .collect())
}

/// Whether a tool of this batch costs enough to be paid in parts: below 20
/// charges the start pays all of them.
pub fn divisible(requirements: &Requirements, batch: u16) -> bool {
    requirements
        .tools
        .iter()
        .flatten()
        .any(|tool| i64::from(tool.count) * i64::from(batch) >= 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of BN: the start pays a twentieth and the remainder of the
    /// division, every later twentieth only the twentieth.
    #[test]
    fn the_start_takes_the_remainder() {
        assert_eq!(
            [40, 47, 19, 20, 0].map(at_start),
            [2, 9, 19, 1, 0],
            "at the start"
        );
        assert_eq!([40, 47, 19].map(per_step), [2, 2, 0], "later");
        // A batch of 3 with 15 charges each: 45 in all.
        assert_eq!((at_start(45), per_step(45)), (7, 2));
    }
}
