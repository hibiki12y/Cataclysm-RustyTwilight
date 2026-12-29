//! What BN says about a kiln, an arc furnace, a fermenting vat or a keg
//! before it asks what to do with it.
use anyhow::Result;
use crt_core::{FurnaceState, Item, Point, ProcessingKind, VesselView, World};

use super::{examine, Language, Message, Session, Tone};

/// One line in both languages.
struct Line(String, String);

fn line(ko: impl Into<String>, en: impl Into<String>) -> Line {
    Line(ko.into(), en.into())
}

/// What to do after the messages.
enum Then {
    /// Ask, or show the list.
    Ask,
    /// Run the only job without a question.
    Run,
    /// Nothing more can be done.
    Stop,
}

fn names(world: &World, kind: Item) -> (String, String) {
    (
        Language::Ko.item_name_of(world, kind).to_owned(),
        Language::En.item_name_of(world, kind).to_owned(),
    )
}

/// BN `iexamine`: hours above one hour, then two coarser steps.
fn burning(seconds: u64) -> Line {
    let minutes = seconds / 60 + 1;
    let hours = seconds / 3600;
    if minutes > 60 {
        let s = if hours == 1 { "" } else { "s" };
        line(
            format!("약 {hours}시간 후 연소가 완료될 것입니다."),
            format!("It will finish burning in about {hours} hour{s}."),
        )
    } else if minutes > 30 {
        line(
            "한 시간 안에 연소가 완료될 것입니다.",
            "It will finish burning in less than an hour.",
        )
    } else {
        line(
            format!("약 {minutes}분 뒤에 연소가 완료될 것입니다."),
            format!("It should take about {minutes} minutes to finish burning."),
        )
    }
}

fn furnace(world: &World, kind: ProcessingKind, state: FurnaceState) -> (Vec<Line>, Then) {
    use FurnaceState::*;
    let arc = kind == ProcessingKind::ArcFurnace;
    let pick = |kiln: Line, furnace: Line| if arc { furnace } else { kiln };
    let there = || {
        pick(
            line("목탄 가마가 있습니다.", "There's a charcoal kiln there."),
            line(
                "여기 아크 용광로가 있습니다.",
                "There's an arc furnace there.",
            ),
        )
    };
    let stop = |text: Line| (vec![text], Then::Stop);
    match state {
        Product => (
            if arc {
                vec![
                    line(
                        "이 화로에는 이미 탄화칼슘이 들어 있습니다.",
                        "This furnace already contains calcium carbide.",
                    ),
                    line(
                        "용광로를 다시 작동시키기 전에 꺼내야 합니다.",
                        "Remove it before activating the arc furnace again.",
                    ),
                ]
            } else {
                vec![
                    line(
                        "이 가마에는 이미 숯이 담겨있습니다.",
                        "This kiln already contains charcoal.",
                    ),
                    line(
                        "가마에 다시 불을 지피기 전에 꺼내야 합니다.",
                        "Remove it before firing the kiln again.",
                    ),
                ]
            },
            Then::Stop,
        ),
        Foreign(item) => {
            let (ko, en) = names(world, item);
            stop(pick(
                line(
                    format!("이 가마에 담긴 {ko}은(는) 숯으로 만들 수 없습니다!"),
                    format!("This kiln contains {en}, which can't be made into charcoal!"),
                ),
                line(
                    format!("이 용광로에는 탄화칼슘으로 만들 수 없는 {ko}이(가) 들어 있습니다!"),
                    format!(
                        "This furnace contains {en}, which can't be made into calcium carbide!"
                    ),
                ),
            ))
        }
        Empty => stop(pick(
            line(
                "이 가마는 비어있습니다. 나무나 뼈를 채운 후 다시 시도해야 합니다.",
                "This kiln is empty.  Fill it with wood or bone and try again.",
            ),
            line(
                "이 용광로는 비어있습니다. 석탄과 석회석 분말 혼합물을 채워넣고 다시 시도하세요.",
                "This furnace is empty.  Fill it with powdered coke and lime mix, and try again.",
            ),
        )),
        TooSmall => stop(pick(
            line(
                "가마에 채운 양이 너무 적어 목탄을 만들 수 없습니다.",
                "The batch in this kiln is too small to yield any charcoal.",
            ),
            line(
                "용광로에 채운 양이 너무 적어 탄화칼슘을 만들 수 없습니다.",
                "The batch in this furnace is too small to yield any calcium carbide.",
            ),
        )),
        NoSource => stop(pick(
            line(
                "가마에 불을 지필 도구가 없습니다.",
                "This kiln is ready to be fired, but you have no fire source.",
            ),
            line(
                "화로는 준비되었지만, 충전된 UPS가 없습니다.",
                "This furnace is ready to be turned on, but you lack a UPS with sufficient power.",
            ),
        )),
        Ready { volume_ml } => {
            let liters = format!("{}.{:02}", volume_ml / 1000, volume_ml % 1000 / 10);
            let text = pick(
                line(
                    format!(
                        "이 가마에는 {liters} L 만큼의 재료가 담겨있으며, 불을 지필 준비가 되어있습니다."
                    ),
                    format!(
                        "This kiln contains {liters} L of material, and is ready to be fired."
                    ),
                ),
                line(
                    format!(
                        "이 용광로에는 {liters} L 만큼의 재료가 담겨있으며, 작동 준비가 끝났습니다."
                    ),
                    format!(
                        "This furnace contains {liters} L of material, and is ready to be turned on."
                    ),
                ),
            );
            (vec![text], Then::Ask)
        }
        Burning { seconds } => (vec![there(), burning(seconds)], Then::Stop),
        Finished => (vec![there()], Then::Run),
    }
}

fn vessel(world: &World, view: VesselView, usable: bool) -> (Vec<Line>, Then) {
    let Some((kind, charges)) = view.content else {
        let mut said = vec![line("통이 비어있습니다.", "This keg is empty.")];
        if view.vat && !usable {
            said.push(line(
                "발효할 수 있는 것이 없습니다.",
                "You have no brew to ferment.",
            ));
        }
        return (said, Then::Ask);
    };
    let (ko, en) = names(world, kind);
    let text = if view.brewing {
        line(
            format!("{ko}의 발효가 진행 중인 발효통입니다."),
            format!("There's a vat of {en} set to ferment there."),
        )
    } else {
        let percent = view.percent;
        line(
            format!("이 통의 내용물은 {ko} ({charges})이며, 현재 {percent}% 만큼 차있습니다."),
            format!("This keg contains {en} ({charges}), {percent}% full."),
        )
    };
    (vec![text], Then::Ask)
}

impl Session<'_> {
    /// Say what BN says about the vessel on the square. `true` if there is
    /// nothing more to ask.
    pub(super) fn examine_vessel(&mut self, at: Point) -> Result<bool> {
        let world = &self.mission.world;
        if !examine::lock_only(world, at) || world.wash_place(at).is_some() {
            return Ok(false);
        }
        self.report_vessel(at)
    }

    /// The menu of a keg for a bathtub, after its content was read out.
    pub(super) fn examine_keg(&mut self, at: Point) -> Result<()> {
        self.report_vessel(at).map(drop)
    }

    fn report_vessel(&mut self, at: Point) -> Result<bool> {
        let world = &self.mission.world;
        let jobs = examine::offers(self, at);
        let (said, then) = if let Some((kind, state)) = world.furnace_state(at) {
            furnace(world, kind, state)
        } else if let Some(view) = world.vessel_view(at) {
            vessel(world, view, jobs.iter().any(|o| o.plan.is_ok()))
        } else {
            return Ok(false);
        };
        for Line(ko, en) in said {
            self.observe_message(Message::new(Tone::Plain, &ko, &en));
        }
        match then {
            Then::Ask if jobs.is_empty() => self.cancel(),
            Then::Ask => return Ok(false),
            Then::Run => {
                if let Some(offer) = jobs.iter().find(|o| o.plan.is_ok()) {
                    self.examine_work(at, offer)?;
                }
                return Ok(true);
            }
            Then::Stop => self.cancel(),
        }
        self.pickup_after_examine(at)?;
        Ok(true)
    }
}
