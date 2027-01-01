//! Painter configuration shares the item-use panel. A saved row holds the
//! physical tool and the color value so translated names cannot change a replay.
use super::{good, After, Key, Language, Page, PanelRow, Session, Step, World};
use anyhow::{Context, Result};
use crt_core::PaintLayer;

const LAYERS: [(PaintLayer, &str, &str); 3] = [
    (PaintLayer::Both, "전경과 배경", "Both"),
    (PaintLayer::Foreground, "전경", "Foreground"),
    (PaintLayer::Background, "배경", "Background"),
];

fn layer_name(world: &World, tool: u64, language: Language) -> &'static str {
    let active = world.painter_layer(tool);
    let (_, ko, en) = LAYERS.iter().find(|(layer, ..)| *layer == active).unwrap();
    language.text(ko, en)
}

pub(super) fn settings(world: &World, tool: u64, language: Language) -> String {
    let layer = layer_name(world, tool, language);
    match world
        .painter_color(tool)
        .and_then(|color| language.paint_name(world, color))
    {
        Some(name) => format!("{layer} · {name}"),
        None => layer.to_owned(),
    }
}

pub(super) fn rows(world: &World, key: Key, language: Language) -> Vec<PanelRow> {
    let Some(can_mix) = world.painter_config(key.tool) else {
        return Vec::new();
    };
    let entry = |payload, label: String, detail: String, active: bool| {
        let mark = if active { "*" } else { "" };
        let mut row = PanelRow::new(
            Key { payload, ..key }.row(),
            [label, detail.clone(), mark.to_owned()],
        );
        row.detail = detail;
        row
    };
    match key.page {
        Page::Painter if can_mix => vec![
            entry(
                0,
                language.text("칠할 부분 변경", "Change Layer").into(),
                layer_name(world, key.tool, language).into(),
                false,
            ),
            entry(
                1,
                language.text("색 변경", "Change Color").into(),
                world
                    .painter_color(key.tool)
                    .and_then(|s| language.paint_name(world, s))
                    .unwrap_or_default(),
                false,
            ),
        ],
        Page::Layer => {
            let active = world.painter_layer(key.tool);
            LAYERS
                .iter()
                .zip(0..)
                .map(|(&(layer, ko, en), id)| {
                    let label = language.text(ko, en);
                    entry(id, label.to_owned(), String::new(), layer == active)
                })
                .collect()
        }
        Page::Swatch if can_mix => {
            let current = world
                .painter_color(key.tool)
                .and_then(|color| world.map().catalog().paint_color_name(color));
            world
                .map()
                .catalog()
                .paint_colors()
                .iter()
                .map(|(&color, name)| {
                    entry(
                        u64::from(color),
                        language.swatch(name),
                        format!("#{color:08x}"),
                        current == Some(name.as_str()),
                    )
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

pub(super) fn choose(game: &mut Session, key: Key) -> Result<Step> {
    let world = &mut game.mission.world;
    match key.page {
        Page::Painter => {
            let page = if key.payload == 0 {
                Page::Layer
            } else {
                Page::Swatch
            };
            return Ok(Step::Page(
                Key {
                    page,
                    payload: 0,
                    ..key
                }
                .row(),
            ));
        }
        Page::Layer => {
            let &(layer, ..) = LAYERS
                .get(key.payload as usize)
                .context("no such paint layer")?;
            world.configure_paint_layer(key.tool, layer)?;
            good(
                game,
                "칠할 부분을 설정했습니다.",
                "You set the paint layer.",
            );
        }
        Page::Swatch => {
            world.configure_paint_color(key.tool, u32::try_from(key.payload)?)?;
            good(game, "칠할 색을 설정했습니다.", "You set the paint color.");
        }
        _ => anyhow::bail!("not a paint setting"),
    }
    Ok(Step::Then(After::Map))
}
