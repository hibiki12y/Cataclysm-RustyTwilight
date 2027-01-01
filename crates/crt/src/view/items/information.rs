//! BN `item::info`: the sections of the item window in their order, with the
//! words and the colour marks of BN. A line without data is left out.
use crt_core::{
    ArmorLayer, ArmorStats, BodyPart, CoverPart, DamageType, DamageUnit, Figure, FigureKind, Item,
    ItemDefinition, ItemInstance, MeleeEstimate, Named, Side, World,
};

use super::View;
use crate::{mission::Mission, view::Language};

mod stores;
mod uses;
pub(super) use stores::place;

/// The colours of the marks, `replace_colors`.
const INKS: [(&str, &str); 7] = [
    ("info", "cyan"),
    ("stat", "light_blue"),
    ("header", "magenta"),
    ("bold", "white"),
    ("good", "green"),
    ("bad", "red"),
    ("neutral", "yellow"),
];

/// One section: its lines, of which the last one can still be open.
#[derive(Default)]
struct Section {
    lines: Vec<String>,
    open: bool,
}

impl Section {
    /// Text that continues an open line after two spaces.
    fn join(&mut self, text: String) {
        match self.lines.last_mut().filter(|_| self.open) {
            Some(line) => *line = format!("{line}  {text}"),
            None => self.lines.push(text),
        }
        self.open = true;
    }

    fn end(&mut self, text: String) {
        self.join(text);
        self.open = false;
    }

    fn line(&mut self, text: String) {
        self.open = false;
        self.end(text);
    }

    /// Text directly behind the last one, as in `10+31 = 41`.
    fn append(&mut self, text: &str) {
        if let Some(line) = self.lines.last_mut() {
            line.push_str(text);
        }
    }
}

fn number(value: f64) -> String {
    format!("<color_yellow>{value:.0}</color>")
}

fn decimal(value: f64) -> String {
    format!("<color_yellow>{value:.2}</color>")
}

fn signed(value: f64) -> String {
    format!("<color_yellow>{value:+.0}</color>")
}

fn painted(mut text: String) -> String {
    for (mark, ink) in INKS {
        text = text
            .replace(&format!("<{mark}>"), &format!("<color_{ink}>"))
            .replace(&format!("</{mark}>"), "</color>");
    }
    text
}

impl View {
    /// The sections that BN divides with a rule.
    pub(in crate::view) fn item_information(
        &self,
        game: &Mission,
        it: ItemInstance,
        description: &str,
    ) -> Vec<Vec<String>> {
        let world = &game.world;
        let Some(def) = world.item_definition(it.kind) else {
            return Vec::new();
        };
        let lang = self.language;
        let figures = world.figures(it.id);
        let mut all = vec![self.basic_lines(game, it, def, &figures)];
        let mut about = Section::default();
        if !description.is_empty() {
            about.line(description.to_owned());
        }
        all.push(about);
        let mut food = food_lines(lang, &figures);
        self.rot_lines(world, it, &mut food);
        all.push(food);
        all.push(container_lines(lang, def));
        all.extend(self.content_sections(game, it));
        let estimate = world.melee_estimate(it);
        all.extend(melee_sections(lang, &figures, estimate.as_ref()));
        all.push(technique_lines(world, lang, def));
        if let Some(estimate) = estimate {
            all.push(average_melee_lines(lang, &estimate));
        }
        all.push(throw_lines(world, lang, it));
        all.push(self.magazine_lines(world, it.kind));
        all.push(self.round_lines(game, it, &figures));
        all.push(self.gun_lines(game, it, &figures));
        all.push(self.magazine_names(world, it));
        all.extend(self.gun_mod_sections(game, it.kind));
        all.extend(self.armor_sections(game, it, def, &figures));
        all.extend(self.book_sections(game, it.kind));
        all.push(self.quality_lines(game, it));
        all.extend(self.final_sections(game, it, def));
        all.into_iter()
            .filter(|section| !section.lines.is_empty())
            .map(|section| section.lines.into_iter().map(painted).collect())
            .collect()
    }

    /// `item::basic_info` before the description.
    fn basic_lines(
        &self,
        game: &Mission,
        it: ItemInstance,
        def: &ItemDefinition,
        figures: &[Figure],
    ) -> Section {
        let (world, lang) = (&game.world, self.language);
        let data = world.map().catalog();
        let mut out = Section::default();
        let materials: Vec<_> = def
            .materials
            .iter()
            .take(12)
            .map(|id| format!("<stat>{}</stat>", lang.named(data, Named::Material, id)))
            .collect();
        if !materials.is_empty() {
            let label = lang.text("재질: ", "Material: ");
            out.line(format!("{label}{}", materials.join(", ")));
        }
        for figure in figures {
            let value = figure.value;
            match figure.kind {
                FigureKind::Volume => out.join(format!(
                    "{}<color_yellow>{value:.3}</color> L",
                    lang.text("부피: ", "Volume: ")
                )),
                FigureKind::Weight => out.end(format!(
                    "{}{} kg",
                    lang.text("무게: ", "Weight: "),
                    decimal(value)
                )),
                _ => {}
            }
        }
        if let Some(owner) = world
            .item_owner(it.id)
            .or_else(|| it.position.and_then(|at| world.land_owner(at)))
        {
            let label = lang.text("소유주: ", "Owner: ");
            out.line(format!("{label}{}", lang.faction_name(world, owner)));
        }
        let group = world
            .inventory_group(it.id)
            .or_else(|| world.inventory_group_for_kind(it.kind));
        if let Some((id, name)) = group {
            let label = lang.text("분류: ", "Category: ");
            let name = lang.inventory_category_label(id, name);
            out.line(format!("{label}<header>{name}</header>"));
        }
        if !def.weapon_categories.is_empty() {
            let categories: Vec<_> = def
                .weapon_categories
                .iter()
                .map(|id| lang.named(data, Named::WeaponCategory, id))
                .collect();
            let label = lang.text("무기 분류: ", "Weapon Category: ");
            out.line(format!("{label}<header>{}</header>", categories.join(", ")));
        }
        out
    }

    /// `item::ammo_info`.
    fn round_lines(&self, game: &Mission, it: ItemInstance, figures: &[Figure]) -> Section {
        use FigureKind::*;
        let (world, lang) = (&game.world, self.language);
        let mut out = Section::default();
        let get = |kind| figures.iter().find(|f| f.kind == kind).map(|f| f.value);
        let shown = |kind| {
            matches!(
                kind,
                RoundDamage | RoundFactor | RoundPierce | RoundArmorMult | RoundRange
            ) || matches!(kind, RoundDispersion | RoundRecoil)
        };
        if !figures.iter().any(|f| shown(f.kind)) {
            return out;
        }
        if let Some((round, _)) = world.magazine_load(it.id) {
            let label = lang.text("<bold>탄약</bold>: ", "<bold>Ammunition</bold>: ");
            out.line(format!("{label}{}", self.item(game, round).1));
        } else if let Some(line) = self.round_type(world, it.kind) {
            out.line(line);
        }
        let pellets = figures
            .iter()
            .find(|f| f.kind == Pellets && f.spaced)
            .map(|f| f.value);
        if let Some(damage) = get(RoundDamage) {
            let label = lang.text("사격 피해량: ", "Damage: ");
            out.join(format!("{label}{}", number(damage)));
            if let Some(count) = pellets {
                out.append(&format!("x{}", number(count)));
            }
            if let Some(factor) = get(RoundFactor) {
                out.append(&format!("/{}", decimal(factor)));
            }
        } else if let Some(factor) = get(RoundFactor) {
            let label = lang.text("피해량 배율:", "Damage multiplier: ");
            out.join(format!("{label}{}", decimal(factor)));
        }
        let armor = get(RoundArmorMult);
        if let Some(pierce) = get(RoundPierce) {
            let label = lang.text("장갑관통력: ", "Armor-pierce: ");
            out.join(format!("{label}{}", number(pierce)));
            if let Some(armor) = armor {
                out.append(&format!("/{}", decimal(armor)));
            }
        } else if let Some(armor) = armor {
            let label = lang.text("장갑 배율: ", "Armor multiplier: ");
            out.join(format!("{label}{}", decimal(armor)));
        }
        out.open = false;
        if let Some(range) = get(RoundRange) {
            let label = lang.text("사정거리: ", "Range: ");
            out.join(format!("{label}{}", number(range)));
        }
        if let Some(dispersion) = get(RoundDispersion) {
            let label = lang.text("분산도: ", "Dispersion: ");
            out.join(format!("{label}{}", number(dispersion)));
        }
        out.open = false;
        if let Some(count) = pellets {
            let label = lang.text("펠릿 수량: ", "Pellet count: ");
            out.line(format!("{label}{}", number(count)));
        }
        if let Some(recoil) = get(RoundRecoil) {
            let label = lang.text("반동: ", "Recoil: ");
            out.line(format!("{label}{}", number(recoil)));
        }
        for note in lang.ammo_notes(world.map().catalog(), it.kind) {
            out.line(note);
        }
        out
    }

    /// `item::gun_info` with the round of the gun, or with the default one.
    fn gun_lines(&self, game: &Mission, it: ItemInstance, figures: &[Figure]) -> Section {
        use FigureKind::*;
        let (world, lang) = (&game.world, self.language);
        let mut out = self.assumed_lines(game, it);
        let get = |kind| figures.iter().find(|f| f.kind == kind).map(|f| f.value);
        type Show = fn(f64) -> String;
        // The gun, the round and both together on one line.
        let sum = |out: &mut Section, label: &str, kinds: [FigureKind; 3], sign, show: Show| {
            let [Some(gun), Some(round), Some(total)] = kinds.map(get) else {
                return;
            };
            let round = match sign {
                "+" => signed(round),
                _ => format!("*{}", show(round)),
            };
            out.line(format!("{label}{}{round} = {}", show(gun), show(total)));
        };
        let Some(range) = get(Range) else {
            return out;
        };
        let label = lang.text("<bold>원거리 피해</bold>: ", "<bold>Ranged damage</bold>: ");
        sum(&mut out, label, [ShotGun, ShotAmmo, ShotTotal], "+", number);
        if let Some(count) = figures.iter().find(|f| f.kind == Pellets && !f.spaced) {
            out.append(&format!("x{}", number(count.value)));
        }
        let label = lang.text("최대 사거리: ", "Maximum range: ");
        out.line(format!("{label}{}", number(range)));
        let label = lang.text("장갑관통력: ", "Armor-pierce: ");
        let kinds = [PierceGun, PierceAmmo, PierceTotal];
        sum(&mut out, label, kinds, "+", number);
        let label = lang.text("피해량 배율:", "Damage multiplier: ");
        let kinds = [FactorGun, FactorAmmo, FactorTotal];
        sum(&mut out, label, kinds, "*", decimal);
        let label = lang.text("장갑 배율: ", "Armor multiplier: ");
        let kinds = [ArmorMultGun, ArmorMultAmmo, ArmorMultTotal];
        sum(&mut out, label, kinds, "*", decimal);
        let label = lang.text("분산도: ", "Dispersion: ");
        let kinds = [DispersionGun, DispersionAmmo, DispersionTotal];
        sum(&mut out, label, kinds, "+", number);
        let reload = lang.text("재장전 시간: ", "Reload time: ");
        for (kind, label, unit) in [
            (
                SightDispersion,
                lang.text("시야 분산도: ", "Sight dispersion: "),
                "",
            ),
            (Recoil, lang.text("실제 반동: ", "Effective recoil: "), ""),
            (Reload, reload, lang.text(" 행동력", " moves")),
        ] {
            if let Some(value) = get(kind) {
                out.line(format!("{label}{}{unit}", number(value)));
            }
        }
        if let Some(value) = get(ReloadRound) {
            let value = number(value);
            out.line(match lang.korean() {
                true => format!("{reload}한 발 당 {value} 행동력"),
                false => format!("{reload}{value} moves per round"),
            });
        }
        if let Some(gun) = world.fitted_gun_stats(it.id) {
            let label = lang.text("필요 기술: ", "Skill used: ");
            let skill = lang.named(world.map().catalog(), Named::Skill, &gun.skill);
            out.line(format!("{label}<info>{skill}</info>"));
        }
        self.gun_store(game, it, &mut out);
        out
    }

    /// `item::armor_info`.
    fn armor_sections(
        &self,
        game: &Mission,
        it: ItemInstance,
        def: &ItemDefinition,
        figures: &[Figure],
    ) -> Vec<Section> {
        use FigureKind::*;
        let (world, lang) = (&game.world, self.language);
        let get = |kind| figures.iter().find(|f| f.kind == kind).map(|f| f.value);
        let mut storage = Section::default();
        if let Some(value) = get(Storage) {
            let label = lang.text("<bold>저장량</bold>: ", "<bold>Storage</bold>: ");
            storage.line(format!("{label}{} L", decimal(value)));
        }
        let stats = world
            .armor_instance_stats(it.id)
            .or_else(|| world.armor_stats(it.kind));
        let (Some(coverage), Some(armor)) = (get(Coverage), stats) else {
            return vec![storage];
        };
        let mut place = Section::default();
        let covered = covered_words(lang, world, it.kind, armor);
        let label = lang.text("<bold>부위</bold>: ", "<bold>Covers</bold>: ");
        place.line(format!("{label}{covered}"));
        let label = lang.text("착용 방식:", "Layer: ");
        let shown_layer = world
            .armor_instance_profile(it.id)
            .map_or_else(|| layer(lang, def), |p| armor_layer(lang, p.layer));
        place.line(format!("{label}<stat>{shown_layer}</stat>."));
        if let Some(warmth) = get(Warmth) {
            let label = lang.text("보온력:", "Warmth: ");
            place.line(format!("{label}{}", number(warmth)));
        }

        let mut guard = Section::default();
        let fits = match (
            world.garment_size_multiplier(it.id),
            world.garment_adjustments(it.id),
        ) {
            (Some(2), _) => lang.text(" <bad>(너무 큼)</bad>", " <bad>(too big)</bad>"),
            (Some(3), _) => lang.text(" <bad>(너무 작음)</bad>", " <bad>(too small)</bad>"),
            (_, Some(a)) if a.fitted => {
                lang.text(" <info>(치수 맞음)</info>", " <info>(fits)</info>")
            }
            (_, Some(_)) if def.flags.contains("VARSIZE") => {
                lang.text(" <bad>(불편함)</bad>", " <bad>(poor fit)</bad>")
            }
            _ => "",
        };
        let covers = lang.text("<bold>보호율</bold>:", "<bold>Coverage</bold>:");
        let hinders = lang.text("<bold>방해도</bold>:", "<bold>Encumbrance</bold>:");
        let groups = armor.portion_groups();
        // One line for each value, or one for all parts with the same value.
        let mut table = |label: &str, tail: &str, unit: &str, values: Vec<u16>| {
            let mut sorted = values.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if let [value] = sorted[..] {
                let all = lang.text("<info>(모든 부위)</info>", "<info>(for all parts)</info>");
                guard.line(format!(
                    "{label} <neutral>{value}</neutral>{unit} {all}{tail}"
                ));
                return;
            }
            guard.line(format!("{label}{tail}"));
            for value in sorted {
                let parts: Vec<_> = groups
                    .iter()
                    .zip(&values)
                    .filter(|(_, &own)| own == value)
                    .flat_map(|(group, _)| group.0.iter().copied())
                    .collect();
                let parts = self.portion_parts(&parts);
                guard.line(format!("  {parts}: <neutral>{value}</neutral>{unit}"));
            }
        };
        if groups.is_empty() {
            table(covers, "", "%", vec![coverage as u16]);
            table(hinders, fits, "", vec![armor.encumbrance]);
        } else {
            let of = |pick: fn(u8, u16) -> u16| groups.iter().map(|g| pick(g.1, g.2)).collect();
            table(covers, "", "%", of(|coverage, _| coverage.into()));
            table(hinders, fits, "", of(|_, encumbrance| encumbrance));
        }
        for (kind, label, last) in [
            (
                GuardBash,
                lang.text(
                    "<bold>방어력</bold>:타격 피해:",
                    "<bold>Protection</bold>: Bash: ",
                ),
                false,
            ),
            (GuardCut, lang.text("절단 피해: ", "Cut: "), false),
            (GuardBullet, lang.text("투사체 피해: ", "Ballistic: "), true),
            (GuardAcid, lang.text("  강산 피해:", "  Acid: "), false),
            (GuardFire, lang.text("화염 피해:", "Fire: "), false),
            (
                GuardEnvironment,
                lang.text("환경 방호력:", "Environmental: "),
                true,
            ),
        ] {
            if let Some(value) = get(kind) {
                guard.join(format!("{label}{}", number(value)));
                guard.open = !last;
            }
        }
        vec![storage, place, guard]
    }

    /// `item::qualities_info`.
    fn quality_lines(&self, game: &Mission, it: ItemInstance) -> Section {
        let (world, lang) = (&game.world, self.language);
        let mut out = Section::default();
        let Some(recipes) = game.recipes() else {
            return out;
        };
        for (id, level) in recipes.qualities(world.item_id(it.kind)) {
            let name = lang.named(world.map().catalog(), Named::Quality, id);
            // BN `TOOL_LIFT_FACTOR`: 500 kg for each level.
            let lift = matches!(id, "JACK" | "LIFT").then_some(i32::from(level) * 500);
            let level = number(level.into());
            out.line(match (lang.korean(), lift) {
                (true, None) => format!("{level}단계 <info>{name}</info> 기능."),
                (true, Some(kg)) => {
                    format!("{level}단계 <info>{name}</info> 기능. <info>{kg}</info>kg까지 들어올림.")
                }
                (false, None) => format!("Has level {level} <info>{name}</info> quality."),
                (false, Some(kg)) => format!(
                    "Has level {level} <info>{name}</info> quality and is rated at <info>{kg}</info> kg."
                ),
            });
        }
        out
    }
}

/// `item::med_info` and `item::food_info`.
fn food_lines(lang: Language, figures: &[Figure]) -> Section {
    use FigureKind::*;
    let mut out = Section::default();
    for figure in figures {
        let value = number(figure.value);
        match figure.kind {
            Calories => out.join(format!(
                "{}{value}",
                lang.text(
                    "<bold>칼로리 (kcal)</bold>: ",
                    "<bold>Calories (kcal)</bold>: "
                )
            )),
            Quench => out.end(format!("{}{value}", lang.text("갈증 해소: ", "Quench: "))),
            Enjoyability => out.line(format!(
                "{}{value}",
                lang.text("섭취시 의욕증가: ", "Enjoyability: ")
            )),
            Healthy => out.line(format!("{}{value}", lang.text("건강도: ", "Healthy: "))),
            Portions => out.line(format!(
                "{}{value}",
                lang.text("사용 가능 횟수: ", "Portions: ")
            )),
            _ => {}
        }
    }
    out
}

/// `item::container_info`.
fn container_lines(lang: Language, def: &ItemDefinition) -> Section {
    let mut out = Section::default();
    let Some(container) = &def.container else {
        return out;
    };
    let mut text = lang.text("이 용기는 ", "This container ").to_owned();
    if container.seals {
        text += lang.text(
            "<info>재밀봉</info>할 수 있으며, ",
            "can be <info>resealed</info>, ",
        );
    }
    if container.watertight {
        text += lang.text("<info>방수</info>이며, ", "is <info>watertight</info>, ");
    }
    if def.preserves {
        text += lang.text(
            "<good>상하는 것을 방지하고</good>, ",
            "<good>prevents spoiling</good>, ",
        );
    }
    let liters = container.capacity_ml as f64 / 1000.0;
    text += &match lang.korean() {
        true => format!("용량이 <info>{liters:.2} 리터</info>입니다."),
        false => format!("can store <info>{liters:.2} liter</info>."),
    };
    out.line(text);
    out
}

/// The attacks of `item::combat_info`, one section for each.
fn melee_sections(
    lang: Language,
    figures: &[Figure],
    estimate: Option<&MeleeEstimate>,
) -> Vec<Section> {
    use FigureKind::*;
    let mut all = Vec::new();
    let mut out = Section::default();
    let title = lang.text("<bold>근접 피해</bold>: ", "<bold>Melee damage</bold>: ");
    for figure in figures {
        let value = number(figure.value);
        let hurt = match figure.kind {
            Bash => lang.text("타격 피해:", "Bash: ").to_owned(),
            Cut => lang.text("절단 피해: ", "Cut: ").to_owned(),
            Pierce => lang.text("관통 피해:", "Pierce: ").to_owned(),
            Hurt(kind) => format!("{}: ", lang.damage_type(kind)),
            MinReach => {
                let label = lang.text("최소 사거리: ", "Minimum range: ");
                out.line(format!("{label}{:.0}", figure.value));
                continue;
            }
            MaxReach => {
                let label = lang.text("최대 사거리: ", "Maximum range: ");
                out.line(format!("{label}{:.0}", figure.value));
                continue;
            }
            ToHit => {
                let label = lang.text("추가 명중률:", "To-hit bonus: ");
                out.end(format!("{label}{}", signed(figure.value)));
                continue;
            }
            AttackMoves => {
                let label = lang.text("공격 당 행동력 소모: ", "Moves per attack: ");
                out.line(format!("{label}{value}"));
                continue;
            }
            Stamina => {
                let label = lang.text("지구력 소모량: ", "Stamina Cost: ");
                out.line(format!("{label}{value}"));
                if let Some(dps) = estimate.and_then(|e| e.dps.get(all.len())) {
                    out.line(lang.text("예상 DPS:", "Typical damage per second:").into());
                    let [best, agile, armored] = dps.map(decimal);
                    out.line(format!(
                        "{}: {best}  {}: {agile}  {}: {armored}",
                        lang.text("최적", "Best"),
                        lang.text("재빠른 적 상대", "Vs. Agile"),
                        lang.text("보호구를 입은 적 상대", "Vs. Armored")
                    ));
                }
                all.push(std::mem::take(&mut out));
                continue;
            }
            _ => continue,
        };
        let title = if out.lines.is_empty() { title } else { "" };
        out.join(format!("{title}{hurt}{value}"));
    }
    all.push(out);
    all
}

/// BN shows the survivor's adjusted cost below the average, separately
/// from the item's base attack time above the techniques.
fn average_melee_lines(lang: Language, estimate: &MeleeEstimate) -> Section {
    let mut out = Section::default();
    out.line(
        lang.text(
            "<bold>평균 근접 피해</bold>:",
            "<bold>Average melee damage</bold>:",
        )
        .into(),
    );
    let [low, high] = estimate.critical;
    let label = lang.text("치명타 확률", "Critical hit chance");
    out.line(format!("{label} <neutral>{low}% - {high}%</neutral>"));
    for &(kind, [ordinary, critical]) in &estimate.damage {
        let (normal, crit) = match kind {
            DamageType::Bash => (
                lang.text("타격 피해:", "Bashing: "),
                lang.text("치명타 타격 피해:", "Critical bash: "),
            ),
            DamageType::Cut => (
                lang.text("베기 피해:", "Cutting: "),
                lang.text("치명타 베기 피해:", "Critical cut: "),
            ),
            DamageType::Stab => (
                lang.text("관통 피해:", "Piercing: "),
                lang.text("치명타 관통 피해:", "Critical pierce: "),
            ),
            _ => continue,
        };
        out.join(format!("{normal}{}", number(ordinary.into())));
        out.end(format!("{crit}{}", number(critical.into())));
    }
    let label = lang.text("공격 당 행동력 소모: ", "Moves per attack: ");
    out.line(format!("{label}{}", number(estimate.moves.into())));
    out
}

/// `item::combat_info` technique lines (`Techniques when worn/wielded`).
fn technique_lines(world: &World<'_>, lang: Language, def: &ItemDefinition) -> Section {
    let mut out = Section::default();
    if def.techniques.is_empty() {
        return out;
    }
    let data = world.map().catalog();
    let describe = |id: &str| {
        let name = lang.technique_name(data, id);
        let mut text = format!("<stat>{name}</stat>");
        if let Some(description) = lang.technique_description(data, id) {
            text.push_str(&format!(": <info>{description}</info>"));
        }
        text
    };
    if def.flags.contains("BLOCK_WHILE_WORN") {
        let block = ["WBLOCK_3", "WBLOCK_2", "WBLOCK_1"]
            .into_iter()
            .find(|id| def.techniques.contains(*id));
        if let Some(id) = block {
            let label = lang.text(
                "<bold>착용 시 기술</bold>: ",
                "<bold>Techniques when worn</bold>: ",
            );
            out.line(format!("{label}{}", describe(id)));
        }
    }
    let names: Vec<_> = def.techniques.iter().map(|id| describe(id)).collect();
    let label = lang.text(
        "<bold>장비 시 기술</bold>: ",
        "<bold>Techniques when wielded</bold>: ",
    );
    out.line(format!("{label}{}", names.join(", ")));
    out
}

/// Format non-zero throw damage components in BN `item::throw_info` order.
fn format_throw_damage(lang: Language, units: &[DamageUnit]) -> Option<String> {
    let mut parts = Vec::new();
    for kind in [DamageType::Bash, DamageType::Cut, DamageType::Stab] {
        let amount: u32 = units
            .iter()
            .filter(|u| u.kind == kind)
            .map(|u| u.amount as u32)
            .sum();
        if amount == 0 {
            continue;
        }
        let label = match kind {
            DamageType::Bash => lang.text("타격 피해: ", "Bash: "),
            DamageType::Cut => lang.text("절단 피해: ", "Cut: "),
            DamageType::Stab => lang.text("관통 피해: ", "Pierce: "),
            _ => continue,
        };
        parts.push(format!("{label}{}", number(f64::from(amount))));
    }
    (!parts.is_empty()).then(|| parts.join("  "))
}

/// BN item::throw_info omits the entire section when range is zero.
fn throw_lines(world: &World<'_>, lang: Language, it: ItemInstance) -> Section {
    let mut out = Section::default();
    let Some(estimate) = world.throw_estimate(it.id) else {
        return out;
    };
    if let Some(dmg) = format_throw_damage(lang, &estimate.base) {
        let label = lang.text(
            "<bold>기본 투척 피해</bold>: ",
            "<bold>Base throw damage</bold>: ",
        );
        out.line(format!("{label}{dmg}"));
    }
    if let Some(dmg) = format_throw_damage(lang, &estimate.damage) {
        let label = lang.text("<bold>투척 피해</bold>: ", "<bold>Throw damage</bold>: ");
        out.line(format!("{label}{dmg}"));
    }
    let label = lang.text("투척 사거리: ", "Throw range: ");
    out.line(format!("{label}{}", number(estimate.range.into())));
    let label = lang.text("투척당 행동력 소모: ", "Moves per throw: ");
    out.line(format!("{label}{}", number(estimate.moves.into())));
    let label = lang.text("지구력 소모량: ", "Stamina cost: ");
    out.line(format!("{label}{}", number(estimate.stamina.into())));
    out
}

/// The sentences behind "Covers:".
fn covered_words(lang: Language, world: &World, kind: Item, armor: ArmorStats) -> String {
    use BodyPart::*;
    use CoverPart::{Body, Foot, Hand, Mouth};
    let covers = |part| world.covers_part(kind, armor, part);
    let mut out = Vec::new();
    for (part, ko, en) in [
        (Body(Head), "<info>머리</info>.", "The <info>head</info>."),
        (Body(Eyes), "<info>눈</info>.", "The <info>eyes</info>."),
        (Mouth, "<info>입</info>.", "The <info>mouth</info>."),
        (Body(Torso), "<info>상체</info>.", "The <info>torso</info>."),
    ] {
        if covers(part) {
            out.push(lang.text(ko, en));
        }
    }
    // A shield is worn on one of the two sides.
    let either = armor.is_shield();
    for (left, right, words) in [
        (
            Body(ArmL),
            Body(ArmR),
            [
                ("<info>한 팔</info>.", "Either <info>arm</info>."),
                ("<info>양팔</info>.", "The <info>arms</info>."),
                ("<info>왼팔</info>.", "The <info>left arm</info>."),
                ("<info>오른팔</info>.", "The <info>right arm</info>."),
            ],
        ),
        (
            Hand(Side::Left),
            Hand(Side::Right),
            [
                ("<info>한 손</info>.", "Either <info>hand</info>."),
                ("<info>양손</info>.", "The <info>hands</info>."),
                ("<info>왼손</info>.", "The <info>left hand</info>."),
                ("<info>오른손</info>.", "The <info>right hand</info>."),
            ],
        ),
        (
            Body(LegL),
            Body(LegR),
            [
                ("<info>한 다리</info>.", "Either <info>leg</info>."),
                ("<info>다리</info>.", "The <info>legs</info>."),
                ("<info>왼 다리</info>.", "The <info>left leg</info>."),
                ("<info>오른 다리</info>.", "The <info>right leg</info>."),
            ],
        ),
        (
            Foot(Side::Left),
            Foot(Side::Right),
            [
                ("<info>한 발</info>.", "Either <info>foot</info>."),
                ("<info>발</info>.", "The <info>feet</info>."),
                ("<info>왼 발</info>.", "The <info>left foot</info>."),
                ("<info>오른 발</info>.", "The <info>right foot</info>."),
            ],
        ),
    ] {
        let (ko, en) = match (covers(left), covers(right)) {
            (false, false) => continue,
            _ if either => words[0],
            (true, true) => words[1],
            (true, false) => words[2],
            (false, true) => words[3],
        };
        out.push(lang.text(ko, en));
    }
    if out.is_empty() {
        out.push(lang.text("<info>없음</info>.", "<info>Nothing</info>."));
    }
    out.join(" ")
}

/// `which_layer` from a resolved [`ArmorLayer`].
fn armor_layer(lang: Language, layer: ArmorLayer) -> &'static str {
    match layer {
        ArmorLayer::Personal => lang.text("개인 오라", "Personal aura"),
        ArmorLayer::Underwear => lang.text("피부에 밀착됨", "Close to skin"),
        ArmorLayer::Regular => lang.text("보통", "Normal"),
        ArmorLayer::Waist => lang.text("허리", "Waist"),
        ArmorLayer::Outer => lang.text("겉", "Outer"),
        ArmorLayer::Belted => lang.text("끈으로 맴", "Strapped"),
        ArmorLayer::Aura => lang.text("외부 오라", "Outer aura"),
    }
}

/// `which_layer`.
fn layer(lang: Language, def: &ItemDefinition) -> &'static str {
    [
        ("PERSONAL", "개인 오라", "Personal aura"),
        ("SKINTIGHT", "피부에 밀착됨", "Close to skin"),
        ("BELTED", "끈으로 맴", "Strapped"),
        ("OUTER", "겉", "Outer"),
        ("WAIST", "허리", "Waist"),
        ("AURA", "외부 오라", "Outer aura"),
    ]
    .into_iter()
    .find(|&(flag, ..)| def.flags.contains(flag))
    .map_or(lang.text("보통", "Normal"), |(_, ko, en)| {
        lang.text(ko, en)
    })
}

#[cfg(test)]
mod tests;
