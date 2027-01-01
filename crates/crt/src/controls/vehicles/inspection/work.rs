//! Short-lived pages of the plan. Only the final choice is recorded, with
//! its physical mount and the selected ally, part appearance or fuel id.
use super::*;
use crate::controls::panels::Page;

const SEAT: u64 = 1;
const ALLY: u64 = 2;
const SHAPE: u64 = 3;
const FUEL: u64 = 4;

struct Choice {
    row: u64,
    label: String,
    value: String,
}

struct Choices {
    title: &'static str,
    target: u64,
    field: &'static str,
    items: Vec<Choice>,
}

impl Choices {
    fn push(&mut self, value: String, label: String) {
        // A late click must refer to the original mount and option even if
        // another fuel disappeared or a different crew seat is now selected.
        let row = self
            .field
            .bytes()
            .chain(self.target.to_le_bytes())
            .chain(value.bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| {
                (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            });
        self.items.push(Choice {
            row: row | 1 << 62,
            label,
            value,
        });
    }
}

fn choices(game: &Session, menu: &PanelMenu, lang: Language) -> Option<Choices> {
    let world = &game.mission.world;
    let (anchored, _) = menu.inspecting(game)?;
    let tr = |ko, en| lang.text(ko, en);
    let (_, pages) = menu.pages.split_first()?;
    let (key, target) = match pages {
        [Page { key, row }] if matches!(*key, SEAT | SHAPE | FUEL) => (*key, *row),
        [Page {
            key: SEAT,
            row: from,
        }, Page { key: ALLY, row }] => {
            let origin = spot(world, anchored, *from)?;
            if origin.new_deck || *from >> 32 != *row >> 32 {
                return None;
            }
            (ALLY, *row)
        }
        _ => return None,
    };
    let at = spot(world, anchored, target)?;
    let v = at.deck;
    let offset = v.parts[at.index].offset;
    if at.new_deck || !world.can_service_vehicle(v.id) {
        return None;
    }
    let (title, field) = match key {
        SEAT => (tr("승무원 좌석 선택", "Choose a crew seat"), ""),
        ALLY => (tr("승무원 선택", "Select crew member"), "vehicle-crew"),
        SHAPE => (tr("부품 모양 선택", "Choose shape"), "vehicle-shape"),
        FUEL => (
            tr("꺼낼 고체 연료 선택", "Unload solid fuel"),
            "vehicle-fuel",
        ),
        _ => return None,
    };
    let mut out = Choices {
        title,
        target,
        field,
        items: Vec::new(),
    };
    match key {
        SEAT => {
            for index in world.crew_seats(v.id) {
                let part = &v.parts[index];
                let [x, y] = part.offset;
                let who = world
                    .seat_crew(v.id, index)
                    .map_or(tr("지정 없음", "unassigned"), |n| {
                        lang.resident_name(world, &n.name)
                    });
                let label = format!(
                    "{} ({y:+},{:+}) · {who}",
                    lang.vehicle_part_name(world, &part.part),
                    -i32::from(x)
                );
                out.items.push(Choice {
                    row: row_id(v.id, part.offset),
                    label,
                    value: String::new(),
                });
            }
        }
        ALLY => {
            let seat = world
                .crew_seats(v.id)
                .into_iter()
                .find(|&i| v.parts[i].offset == offset)?;
            if world.seat_crew(v.id, seat).is_some() {
                out.push(
                    String::new(),
                    tr("지정 해제", "Clear assignment").to_owned(),
                );
            }
            for npc in world.npcs().filter(|n| world.is_player_ally(n.id)) {
                out.push(
                    npc.id.to_string(),
                    lang.resident_name(world, &npc.name).to_owned(),
                );
            }
        }
        SHAPE => {
            let shapes = world.vehicle_shapes(v.id, offset);
            if shapes.len() < 2 {
                return None;
            }
            for (id, glyph, active) in shapes {
                let marker = if active {
                    tr(" (현재)", " (current)")
                } else {
                    ""
                };
                let label = format!("{glyph}  {}{marker}", lang.vehicle_part_name(world, id));
                out.push(id.to_owned(), label);
            }
        }
        FUEL => {
            for (id, count) in world.vehicle_solid_fuels(v.id) {
                let name = lang.item_name_by_id(world.map().catalog(), &id);
                out.push(id.clone(), format!("{name} ×{count}"));
            }
        }
        _ => return None,
    }
    (!out.items.is_empty()).then_some(out)
}

pub(super) fn valid(game: &Session, menu: &PanelMenu) -> bool {
    menu.cursor.is_none()
        && menu.edit.as_ref().map_or(true, |e| e.is_filter())
        && choices(game, menu, Language::En).is_some_and(|work| {
            menu.row
                .map_or(true, |id| work.items.iter().any(|item| item.row == id))
        })
}

pub(super) fn list(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let mut list = ListPanel::new(INSPECTION.id, lang.text("차량 조사", "Examine vehicle"));
    if let Some(work) = choices(game, menu, lang) {
        list.title = work.title.to_owned();
        list.rows = work
            .items
            .into_iter()
            .map(|item| PanelRow::new(item.row, [item.label]))
            .collect();
        list.action('.', lang.text("선택", "Choose"));
    }
    list
}

pub(super) fn actions(world: &World, at: &Spot<'_>, list: &mut ListPanel, lang: Language) {
    let v = at.deck;
    if at.new_deck || !world.can_service_vehicle(v.id) {
        return;
    }
    if !world.vehicle_solid_fuels(v.id).is_empty() {
        list.action('d', lang.text("고체 연료 꺼내기", "Unload fuel"));
    }
    if !world.crew_seats(v.id).is_empty() {
        list.action('w', lang.text("승무원 배정", "Assign crew"));
    }
    if world.vehicle_shapes(v.id, v.parts[at.index].offset).len() > 1 {
        list.action('p', lang.text("모양 변경", "Change shape"));
    }
}

pub(super) fn choose(game: &mut Session, row: u64, action: char) -> Result<()> {
    let mut page = Page { key: 0, row };
    if game.panel.pages.len() == 1 {
        page.key = match action {
            'd' => FUEL,
            'p' => SHAPE,
            'w' => SEAT,
            _ => bail!("unknown vehicle work"),
        };
    } else {
        ensure!(action == '.', "choose a vehicle option");
        let work =
            choices(game, &game.panel, Language::En).context("vehicle work no longer available")?;
        let choice = work
            .items
            .into_iter()
            .find(|item| item.row == row)
            .context("vehicle choice no longer available")?;
        if !work.field.is_empty() {
            let deed = Deed::Text {
                field: work.field.to_owned(),
                text: choice.value,
            };
            game.perform(&INSPECTION, work.target, deed)?;
            if game.panel.id == INSPECTION.id {
                game.panel.pages.truncate(1);
                game.panel.row = Some(work.target);
                game.panel.filter.clear();
                game.panel.read = 0;
            }
            return Ok(());
        }
        page.key = ALLY;
    }
    let mut next = game.panel.clone();
    next.pages.push(page);
    next.row = None;
    next.filter.clear();
    next.read = 0;
    let work = choices(game, &next, Language::En).context("vehicle work no longer available")?;
    next.row = Some(work.items.first().context("missing choice")?.row);
    game.panel = next;
    Ok(())
}
