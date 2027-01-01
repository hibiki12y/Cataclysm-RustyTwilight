//! Cataclysm: Rusty Twilight terminal client and replay tool.

mod checkpoint;
mod client;
mod compat;
mod controls;
mod creation;
mod garage;
#[cfg(feature = "graphics")]
mod graphics;
mod hazard;
mod map_notes;
mod messages;
mod mission;
mod mod_notice;
mod residents;
mod safe_mode;
mod terminal;
#[cfg(test)]
mod tests;
mod translate;
mod view;
mod web;
mod worldgen;

use std::collections::hash_map::RandomState;
use std::env;
use std::ffi::OsString;
use std::hash::BuildHasher;
use std::io::{self, IsTerminal, Write};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{ArmorStats, BodyPart, Catalog, DamageType, Item, Side, Survivor, WeaponWear};

use compat::Notice;
use controls::{Mode, Session};
use mission::{InjuryStart, Mission, Phase, PickupMode, ShelterKit, Start, Wound};
use translate::{Languages, Locale, LOCALES};
use view::{Language, SpawnFormat, View};

const NAME: &str = "Cataclysm: Rusty Twilight";
const DATA_HINT: &str = "could not load BN data. Use --data-dir PATH to select data/json";

const HELP: &str =
    "crt [--data-dir PATH] [--lang ko|en|ID] [--seed N|random] [--survival] [--campaign] [--tutorial] [--wandering-hordes] [--random-npcs] [--encounter MAP_ID]
    [--import-bn SAVE | --import-bn-world SAVE] [--mods ID,...] [--lua-mods ID,...] [--mods-dir PATH]
    [--profession ID] [--scenario ID] [--age N] [--female] [--start-location ID]
    [--intelligence N] [--perception N] [--trait ID] [--skill ID:LEVEL] [--freeform]
    [--new-world] [--world-name NAME] [--world-option NAME=VALUE]
    [--start-day N] [--start-hour N] [--season-days N] [--augmentation-kit] [--surgery-kit | --implant-kit] [--mutation-kit] [--smart-purifier] [--active-mutation ID] [--magical-nights]
    [--sector MAP_ID] [--strength N] [--dexterity N] [--melee N] [--stamina N]
    [--quest-giver NPC_ID] [--quest-id MISSION_ID] [--site BUILDING] [--hazard FIELD:INTENSITY] [--ranged] [--ranged-kit ID] [--combat] [--injuries] [--wound PART:TYPE:DAMAGE]
    [--shelter-item ID | --water-kit | --armor-kit] [--manual-pickup [--dangerous-pickups]]
    [--rules RELEASE] [--weapon-wear normal|always|off] [--load PATH] [--save PATH] [--autosave PATH]
    [--check-data | --list-items | --item-info ID | --list-monsters | --monster-info ID |
     --list-recipes | --recipe-info ID | --list-constructions | --construction-info ID |
     --list-maps [--expanded] | --list-sites | --audit-missions | --audit-mission ID |
     --mapgen ID [--spawns map|json] |
     --overmap | --route | --demo | --replay KEYS | --replay-file PATH]

  --tutorial       Learn the game in short chapters. The progress is kept in
                   crt-tutorial-2.json, or in the file of --save.
  --data-dir PATH  BN JSON and JSONC directory (data/json by default)
  --import-bn SAVE Start a new campaign from a living BN v29 or v30 survivor.
                   Preview with --character-info. World, NPCs and quests start fresh.
                   Save to a separate CRT file. The original is not needed to resume.
  --import-bn-world SAVE  Import saved BN areas linked by walkable borders and stairs.
                   Close BN first. SQLite worlds require --features bn-sqlite.
                   Imported worlds start with manual pickup.
                   Choose manual and automatic slots outside the source directory.
  --new-world      Choose the mods, the options and the name of a new world on
                   the pages of BN, then start its campaign.
  --world-option NAME=VALUE  Set an option of a new --campaign world, such as
                   CITY_SIZE=12. Repeat it for more options. --world-name NAME
                   names the world. The save keeps both.
  --list-world-options  List the options with their default, values and name.
                   Add --mods to see the options that a mod sets.
  --list-mods      List installed BN mods. --mod-info ID shows dependencies and audit.
  --mods ID,...    Load BN data in dependency order. Scripts remain disabled.
                   A BN import uses the mods.json of its world without this option.
  --mods-dir PATH  Use this directory in place of the standard mods directory. It
                   must lie beside the BN JSON core and hold every mod, also bn.
  --include-obsolete  Include hidden mods in a query or new selection.
  --lua-mods ID,...  Explicitly run these active mods in a build with --features lua.
                   Works with --web, --lobby, --campaign and --survival.
                   Repeat the same list when resuming a saved game.
                   Saved games restore their data mods and verify both fingerprints.
                   With Skills Through Kills, use %] to open skills, J/K to select
                   and Enter, . or Y to confirm the displayed XP cost.
                   A Lua startup menu accepts option numbers or 0 to cancel.
                   Answer NPC interaction questions with Y or N.
                   With change_hairstyle, 0H opens carried haircut tools. Choose
                   the tool, category and appearance with J/K or a number and .
  --lua-training   Place the two stationary demonstration robots next to you in
                   a new valley --campaign with --lua-mods lua_special_attack_demo.
  --lang ko|en|ID  Display language (Korean by default). ID is one of 13, such as fr_FR.
                   Screen text is in Korean or English, and files translate game names and text.
                   In the terminal press F1 for actions. Browse with arrows,
                   choose with Enter and close with Esc.
                   Esc on the map opens the main menu to save or quit.
  --seed N|random  Choose a valley, map preview or encounter seed (u64)
  --survival       Start the valley with gear and three zombie types (default seed 42).
  --wandering-hordes   Enable wandering zombie hordes in a new --campaign.
                   Loud gunfire attracts nearby groups. Open m to check signs.
                   The choice is saved in the campaign and defaults to off.
  --random-npcs    Let new survivors arrive in a new --campaign, as BN's
                   RANDOM_NPC does. NPC_DENSITY of the data sets how often.
                   The choice is saved in the campaign and defaults to off.
  --campaign       Explore beyond the valley without a relay deadline. Enables
                   survival, injuries, combat and ranged weapons. Default seed 42.
                   Open m for the region map. Use g to select east, south, west,
                   north or off. Use > to walk to the selected exit. Step outward
                   to cross. Press [ to go down or ] to go up at stairs and ladders.
                   Try --campaign --replay 'aeddva g>>>>>>>>>>>>da'
                   Open _ for movement. Use U to stand, C to crouch, L to go prone
                   and S to surface. Choose a numpad direction, then G to climb,
                   V to vault, F to push furniture or B to pull it toward you.
                   Use > to push a friendly creature one tile away.
                   The attempt costs 30 moves even if the destination is blocked.
                   Select livestock with _ and a direction. Use , to milk or X to shear,
                   [ ] to select a container, X for 10 seconds or . to finish.
                   Milk without a bottle with E to drink or G to pour on the ground.
                   Use 1-9 for the square (5 at your feet), [ ] for the amount, then .
                   Press _ to resume animal work, then N to cancel or . to finish.
                   For an idle mech or utility robot, use - and . to swipe the ID card
                   it needs. Then use - and . on a mech to change its battery, M to pilot,
                   * to aim, and _ with an exit direction and D to dismount.
                   On a grocery bot, - opens its friendship menu. Type the minutes
                   (10 cash-card cents each) and press . to pay.
                   On a friendly robot, - and . deactivate it into its item (a pet
                   mech lists the battery first; press ] to reach it). Press ] past
                   deactivation to reload or unload its gun with . (100 moves).
                   Select an inactive robot with , or ; and press A to deploy.
                   Choose a free adjacent square. Drones place themselves.
                   Robots take compatible loose ammo even if they turn hostile.
                   Blocked placements cost nothing.
                   Press ) for the zone manager: loot and work zones.
                   Press ^ for the lamp and & to shout. Moving, fighting and
                   gunfire also make noise. Try --campaign --start-hour 0 --replay '^&'
                   Food and drinking water are north of the shelter start.
                   Select an item with , or ; and press ! to eat, drink or take a dose.
                   Press i to check remaining antibiotic and recovery times.
                   In the ~ menu press z to switch between waiting and sleeping.
                   Use ~ for the calendar and longer waits. Choose 1 for a minute,
                   2 for five minutes, 3 for an hour, 4 sunrise, 5 sunset, 6 midnight,
                   7 for a day or 8 for eight hours. Press ~ again to cancel.
                   Choose 9 to catch your breath or # to wait for other weather.
                   Both also stop when an enemy comes into sight.
                   Press 0 for traits (V), doses (D), implants (B), installation (I)
                   and battery fuel (F). Switch pages with [ ] and confirm with .
  --augmentation-kit   Add battery storage, a battery system, a cell and a light CBM.
                   Doses of beast mutagen and purifier are on the shelter shelf.
                   Try --campaign --augmentation-kit --replay '0i.0f*4.0b2.'
  --active-mutation ID   Start with a powered trait. Repeat for compatible abilities.
                   Use 0A and . to toggle or trigger. Choose BIOLUM1, BIOLUM2,
                   M_BLOOM, NAUSEA, SHELL2, VINES3, VOMITOUS, WEB_ROPE,
                   WEB_WEAVER or WINGS_INSECT. Can be combined with --mutation-kit.
  --smart-purifier Carry one prefilled syringe. Enable mutation conflicts, clothing
                   restrictions and selective purification. Use 0Y, select a trait
                   and press . to remove it. Try --mutation-kit --replay '0d.0p.'.
  --mutation-kit   Carry a syringe, alpha and beast serums, generic serum and purifier.
                   Open 0D, select a test tube and press . to inject one dose.
                   Check category scores and threshold progress in 0V.
  --implant-kit    Include advanced CBMs, internal fuel tanks and solar charging.
                   Use 0F to load fuel. Toggle a generator in 0B to burn one charge per turn.
                   Use 0I/0X away from the Autodoc for manual surgery. Use 0Z to
                   sterilize a recovered CBM with an autoclave or chemicals.
  --surgery-kit    Start by an Autodoc, couch, anesthesia kit and ethanol flask.
                   Includes storage, battery and ethanol implants and spare CBMs.
                   Use 0I to install, 0X to remove, 0F for cells or bottled fuel,
                   0G for a grid cable. Check risks and resources before pressing .
                   A failed installation still attaches the CBM. Removal can fail.
  --magical-nights Enable Magical Nights spells and carry a beginner's spellbook.
                   Move into the light first (W in the default shelter).
                   Use 0M. to learn or practice, 0S to select and . to cast.
                   Aim with , or ; for creatures and allies, H/L/U/N for ground.
                   Learn Phase Door with 0M2. or create a reading light with 0M3.
                   Use --shelter-item priest_beginner for a healing and blessing
                   manual north of camp, or spell_scroll_summon_cats to summon.
                   Try spell_scroll_crystallize_mana for a crystal and 60s of
                   fatigue, or martial_note_sprint for a directed dash.
                   These options require a new campaign. Saves retain the choice.
  --character-info Resolve a character and equipment as JSON (default seed 42).
  --list-scenarios List BN scenario IDs. --list-professions accepts --scenario ID.
  --list-start-locations  List BN starting locations. Filter with --scenario ID.
                   Use --freeform to choose any listed ID, including water_tower.
  --list-traits    List starting traits. --list-skills lists skill IDs.
  --profession ID  Choose an occupation for a new --campaign or --character-info.
                   Add --scenario ID, --start-location ID, --age N or --female.
                   Use --trait ID and --skill ID:LEVEL repeatedly for different IDs.
                   Buy levels 2-10 before profession bonuses. --freeform skips point limits.
                   Set strength, dexterity, intelligence and perception from 4 to 20.
                   Try --campaign --profession soldier --replay '%]'. Use % to open
                   or close the character sheet, [ ] to change page and j/k to scroll.
  --list-recipes   List BN recipe IDs. Use --recipe-info ID for requirements.
                   In a new campaign, open +, search with /, confirm with Enter or .
                   Select with j/k, inspect with a/d and set a batch with *N or [ ].
                   Press . to work up to 10 minutes. Resume with +> or abandon with +x.
                   Try --campaign --replay '+/pointy_stick.*13.+>'
                   Select an item in , or ; and use B to read, M to mend, Z to dismantle.
  --list-constructions   List building plans. Use --construction-info ID for details.
                   In campaigns press | and a numpad direction, then B to build,
                   / to filter, J/K to select, A/D for requirements and . to work.
                   Work up to 10 minutes at once. Use |> to resume or |- to abandon.
                   T tills, S sows a carried seed, H harvests, V switches power,
                   F shows contamination risk and fills a vessel from a pump or river.
                   Boil raw water with + or select the bottle and press Y to use a
                   water purifier or tablets. Try --shelter-item pur_tablets.
                   M moves furniture to a second direction and X bashes the square.
                   L lights firewood with matches. E spends water to douse a fire.
                   Press 5 to wait and search for traps. Walking also searches.
                   Inspect a known adjacent trap with | and a direction, then Y.
                   Confirm with . to try disarming it. Example for east: |6y.
                   Auto-travel avoids known hazards and stops on new discoveries.
                   Press \" near a friendly survivor. [ and ] switch neighbors.
                   I talks, M shows the mission, A accepts, C completes, X abandons.
                   On an unfinished hunt, ! previews a false report and its chance.
                   Confirm with . or Enter. M returns to the mission without reporting.
                   O declines an offer without taking it. L rereads the last reply.
                   J/K scroll. Press . to close a reply or M to review the job.
                   Y compares your skills with this survivor. J/K select, . closes.
                   F follows, G guards, T settles, V forages. S sells, B buys, D donates.
                   Select a row with J/K or a number and confirm with . or Enter.
                   Press $ near a vehicle. B boards or exits, E toggles the engine,
                   L toggles lights, Y the fridges and K the freezers.
                   J lists individual coolers. Choose a row and press . to switch it.
                   $= shows power cables for parked vehicles. Choose a row with J/K
                   or a number, then press . to connect or recover a jumper cable.
                   $- lists transfers between vehicle tanks and nearby vessels.
                   Choose a row, optionally enter * and an amount, then press .
                   Draining a tank requires a hose.
                   O stores cargo (< > to pick a hold), T retrieves it, F refuels,
                   C charges a cell and U charges the vehicle. M repairs, X removes
                   and I installs a part by /id. W/S throttle, A/D steer, 5 brakes.
                   $N starts a chassis with a nearby frame. H extends a selected
                   mount (optional /id). W/A/S/D choose direction and . confirms.
                   Z folds an empty parked vehicle and $V unfolds a nearby one.
                   Try --campaign --profession mechanic --skill fabrication:2.
  --list-vehicles       List vehicles. Use --vehicle-info ID for the ordered mounts.
  --list-vehicle-parts  List parts. Use --vehicle-part-info ID for tools and flags.
  --list-vehicle-groups List spawn groups. Use --vehicle-group-info ID for weights.
  --quest-id MISSION_ID  Start a supported BN mission at its original step.
                   Accept at the shelter with \"a. and travel east to the site.
                   Use \"e. beside the marked animal, computer or peaceful target.
                   Talk with \"i. for contacts. Return to the giver with \"c.
                   For jobs with optional credit, use \"u. to decline payment.
  --quest-giver NPC_ID   Choose the friendly shelter resident and their original BN offer.
                   Try --campaign --quest-giver isherwood_carlos --shelter-item anvil
                   with --replay '\"a.\"c.\"m' to finish the first job and see the next.
                   At a requested contact, confirm I and . to deliver the message.
  --list-npcs      List survivor and hostile NPC templates. Use --npc-info ID for details.
  --list-missions  List BN quests. Use --mission-info ID for the goal and rewards.
  --audit-mission ID  Try one campaign start at --seed N (default 42). Accept a
                   shelter offer and verify that its checkpoint reopens unchanged.
  --audit-missions Run that check for every mission. The JSON report includes
                   field issuers, mission chains, maps, floors and errors.
                   Each chain lists the start and its distinct follow-ups.
                   No slots are written.
  --list-factions  List factions. Use --faction-info ID for starting relations.
  --list-sites     List building IDs with a connected entrance for this seed (default 42).
  --site BUILDING  Start at a connected building east of the valley. Try hospital,
                   school, campground or town_hall. Step west to return to the valley.
                   At a lab, take a science ID and use |, direction, C, . at its reader.
                   A one-way escape shown beside ] cannot be reversed.
                   Use |, direction, G for a gate lever, U to climb a chain-link fence
                   or N to descend a ledge. Check drop height before confirming with .
  --hazard FIELD:INTENSITY   Start a new campaign in a field at intensity 1-3.
                   Any BN field type works, for example fd_fire, fd_acid, fd_water,
                   fd_electricity, fd_cold_air2, fd_smoke, fd_toxic_gas, fd_nuke_gas,
                   fd_fungal_haze, fd_web, fd_fog, fd_blood, fd_sludge or fd_plasma.
                   Some have fewer than three intensities.
                   Use # for weather, field contact and exposure.
                   G/S scan the ground/self with a Geiger counter and light cell.
                   B reads an implanted dosimeter. # closes the panel.
                   Try --campaign --hazard fd_smoke:2 --replay '~1#'
                   # shows the hottest and coldest body parts and frostbite risk.
                   Wear boots and gloves to stay warm. Wet clothing loses insulation.
  --start-day N    Campaign day offset from the first spring (0-65535, default 15)
  --start-hour N   Campaign starting hour (0-23, default 8)
  --season-days N  Campaign days per season (14-127, default 30)
  --sector MAP_ID  Connect a BN sector to the survival shelter. Press > at the
                   shelter to enter, < at the arrival tile to return. G marks the exit.
                   The relay clock keeps running. Try --survival --sector cave --replay '><'
  --encounter MAP_ID  Explore a populated BN sector without a relay or time limit.
                      Uses survival rules and seed 42 by default. Try
                      --encounter prison_1_b_9_hidden --replay ssss
  --ranged         Enable firearms, bows, throwing, combat and injuries. Use with
                   --survival, --encounter or --item-info. Use : to reload, - to unload,
                   * to target, [ or ] to cycle, + to aim and . to fire. * cancels.
                   To throw an item, use ; then its number and @, aim and press .
                   In campaign aim mode press M to cycle firing modes where available.
                   Firing cycles a spent casing for 50 extra moves. Unload and reload
                   heavily fouled guns to loosen debris. Seals prevent wet misfires.
                   In campaigns select a carried gun mod in ; and press G to install.
                   On the wielded gun, G lists parts. Select one and press G to remove.
  --ranged-kit ID  Start with an unloaded weapon, compatible ammunition, any required
                   magazine and a grenade if available. Enables --ranged. Try
                   --survival --ranged-kit glock_19 --replay ':*d+.'
  --combat         Enable hit, dodge and critical rolls, typed damage, layered clothing,
                   armor wear and injuries. Use ? for the last exchange, [ and ] to page.
                   Also works with --item-info ID and --monster-info ID.
  --injuries       Track body parts, pain, bleeding and treatment in survival or encounters.
                   Press f, then 1 torso, 2 head, 3/4 left/right arm, 5/6 left/right leg.
                   Press f again to cancel. Save with p even while selecting a body part.
  --wound PART:TYPE:DAMAGE   Start injured (enables --injuries). Parts are torso, head,
                   eyes, arm_l, arm_r, leg_l or leg_r. Types are bash, cut, stab, bullet
                   and bite. Try --survival --wound leg_l:cut:18 --replay sf5
  --rules RELEASE  Start a new --campaign with the rules of an earlier release,
                   for example 0.209.0. A save keeps its rules: omit it on --load.
                   It cannot be combined with --import-bn or --import-bn-world.
  --strength N     Survival strength, 1-20 (default 8)
  --dexterity N    Survival dexterity, 1-20 (default 8)
  --melee N        Survival melee skill, 0-10 (default 0)
  --stamina N      Starting stamina, 0 to the data maximum (default full, normally 10000)
  --shelter-item ID  Place two copies one square north of the survival start
                     (default bat_metal_bolted if present in the BN data)
  --water-kit      Start survival with a bottle of clean water and an empty IV bag
                   in place of the two bats north of the shelter start.
  --armor-kit      Replace the two bats with gloves, a shield, a fencing gauntlet,
                   steel plating and a greatclub for survival.
  --weapon-wear normal|always|off
                   Survival melee wear per hit. Normal uses material and skill,
                   always damages breakable weapons on every hit, off disables wear.
                   In new campaigns the same setting controls parry wear and
                   projectile interceptions. Passive armor wear is separate.
  --manual-pickup  Select nearby items with , instead of collecting them on a step.
                   In survival, check weight and storage. First gear can go straight on.
  --dangerous-pickups  With --survival --manual-pickup, allow up to 4x safe weight.
  --load PATH      Resume a CRT checkpoint, including its seed and mode
  --save PATH      Save on exit or after replay. Also sets the manual save path.
  --autosave PATH  Save every 60 game seconds in live play, on crossing a map,
                   on clean exit and after a successful replay. A previous valid
                   save is kept at PATH.bak. Loading can recover a damaged file.
  --overmap        Print the regional map (default seed 0, or 42 with --survival)
  --route          Print a winning sequence for --replay
  --check-data     Validate tiles, palettes, supported maps, spawns and the mission
  --list-items     List concrete BN item ids, one per line
  --item-info ID   Print the resolved BN fields and CRT equipment stats as JSON
  --list-monsters   List concrete BN monster ids with resolved stats
  --monster-info ID Print a monster's inherited stats and initial attitude as JSON
  --list-maps      List original standalone BN mapgen ids, one per line.
  --expanded       Include supported nested and rotated maps with --list-maps.
                   All supported ids work with --mapgen, --encounter or --sector.
  --mapgen ID      Preview one 24x24 terrain and furniture map (default seed 0)
  --spawns map|json  With --mapgen, overlay placements or print JSON.
                     Includes item and monster groups and place_loot.
                     Coordinates start at [0,0] in the top left.
  --demo           Play a winning route and print the final map
  --replay KEYS    Simulate keys and print the final state as JSON
  --replay-file PATH   Read the same keys from a UTF-8 file (up to 32 MiB).
                   Line breaks separate stages. Spaces count inside searches.
  -h, --help       Show help
  -V, --version    Print the version

Run crt without arguments to play the fixed relay mission.
Move with arrows, WASD, hjkl or numpad 1-9. Diagonals also use yubn.
Bump a door to open it, or type o/c followed by a direction to open/close.
In the valley, m toggles the overmap and g toggles guidance to the next goal.
By default, step on * batteries, ! bandages or & mixed supplies to collect everything.
Press i for inventory. Use , for nearby items or ; for carried items.
Move with W/S or type an item number. Enter or . picks up or drops here.
For carried items use e to equip, * then a count to split, d then a direction
to drop nearby. T sorts, / searches by BN id or name (. ends search).
In either list press F on a filled container, then choose a target and press Enter
to pour one charge. With --survival --water-kit try ,12f13. twice at the start,
or ;12f13. if carrying the bottle. F outside the lists still uses a bandage.
In survival, select a carried battery with ; and its item number. Press C to
charge within one square of the shelter start or U to discharge anywhere.
Enter an amount and press Enter or . to confirm. Omit the amount for all.
Try --survival --shelter-item light_battery_cell --replay 'w;12c.;12u40.'.
Esc or the menu key cancels. Try --survival --replay \",12. ;12e ;12d6\".
Step into a monster to strike. In the valley, look for Z (zombie), z (decayed)
or B (tough). In an encounter, use , to pick up loot from the adjacent square.
In a new campaign, select a mask with ; and press A to prepare its filter.
Wear it with E for protection. The item list shows the remaining filter charges.
Select a worn shield with ; and its number. Use [ for the left side or ] for the right.
Try --survival --armor-kit --replay 'w;14e;13e;13]'.
Inspect weapon condition with ; or i. A broken weapon leaves your hands empty.
Try --survival --weapon-wear always --shelter-item bat --replay 'w;13esssssss'.
Press ! in movement mode to toggle running for free. Running needs over 10%
stamina to start. Dropping to 10% or less on a step switches you back to walking.
G estimates travel time at your current pace, including any switch back to walking.
In the valley, walk left for the bat (e), cudgel (t) and wooden flail (z), or right for the
leather jacket (v) and Kevlar vest (x). Check coverage and reach with i.
Go north one step for two bolted bats. Press = to wield or stow a new melee weapon.
With the flail, press / then a direction to strike up to two squares away.
The first enemy in that direction is hit. A wall or closed door stops the attack.
Select gear to equip or switch it. Select it again to put it away. Press f to bandage.
These keys also work from the inventory. Gear changes cost 1 s at normal speed.
Below 25% stamina, attacks take longer. Wait to recover. Check costs with i.
In new campaigns, @ opens tactics. @G attempts to break free from grabs or webs.
Stepping into a web consumes it. A step or wait also spends a turn trying to escape.
@V shows visible threats and their attack cooldowns. Use [ and ] to change tabs.
Use @C then X to pulp or B to butcher a nearby corpse with a butcher tool.
In the list of ways to butcher, Y accepts human remains.
@M selects a carried manual, @S a style and @T an attack. Confirm with Enter or .
Use @TK. for weighted automatic techniques or @T1. for basic attacks.
Counters and defensive techniques respond automatically when eligible.
The @T list shows conditional attacks and their requirements. Move for Capoeira
momentum, or wait a turn in Tai Chi. A dormant selection resumes with its buff.
Try --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2.'
Press p in live play to save to --save, --load or crt-save.json, in that order.
Use --load, --save and --autosave only with play or --replay. Loading restores seed, mode and stats.
Wait with . or 5, restart with r, quit with q. In live play r asks first and y confirms.
In --replay r restarts at once. Replay spaces are ignored outside searches.";

enum Command {
    Play,
    CheckData,
    ListMods,
    ListWorldOptions,
    ModInfo(String),
    Character(creation::Query),
    ListItems,
    ListConstructions,
    ConstructionInfo(String),
    ListRecipes,
    RecipeInfo(String),
    ListMonsters,
    MonsterInfo(String),
    ItemInfo(String),
    ListMaps,
    ListSites,
    Residents(residents::Query),
    AuditMissions(Option<String>),
    Garage(garage::Query),
    Mapgen(String),
    Overmap,
    Route,
    Demo,
    Replay(String),
}

#[derive(Default, PartialEq)]
struct SurvivorOptions {
    strength: Option<u8>,
    dexterity: Option<u8>,
    melee: Option<u8>,
    stamina: Option<u32>,
}

impl SurvivorOptions {
    fn resolve(&self, data: &Catalog) -> Survivor {
        let defaults = Survivor::new(data);
        Survivor {
            strength: self.strength.unwrap_or(defaults.strength),
            dexterity: self.dexterity.unwrap_or(defaults.dexterity),
            melee: self.melee.unwrap_or(defaults.melee),
            stamina: self.stamina.unwrap_or(defaults.stamina),
        }
    }
}

fn number<T: std::str::FromStr>(
    field: &mut Option<T>,
    flag: &str,
    value: Option<std::ffi::OsString>,
) -> Result<()> {
    ensure!(field.is_none(), "{flag} can only be used once");
    *field = Some(
        value
            .and_then(|v| v.to_str()?.parse().ok())
            .with_context(|| format!("{flag} requires an unsigned integer"))?,
    );
    Ok(())
}

fn default_data_dir() -> PathBuf {
    // Cargo may put the binary outside the checkout and run tests from a member crate.
    let starts = [env::current_dir().ok(), env::current_exe().ok()];
    starts
        .iter()
        .flatten()
        .flat_map(|path| path.ancestors())
        .map(|dir| dir.join("data/json"))
        .find(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from("data/json"))
}

fn print_ids<'a>(ids: impl Iterator<Item = &'a str>) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for id in ids {
        if let Err(error) = writeln!(out, "{id}") {
            if error.kind() == io::ErrorKind::BrokenPipe {
                break;
            }
            return Err(error);
        }
    }
    Ok(())
}

fn replay_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .with_context(|| format!("cannot open replay {}", path.display()))?;
    ensure!(file.metadata()?.is_file(), "expected a regular replay file");
    let mut text = String::new();
    // A replay holds only actions, so it stays much smaller than a checkpoint.
    const MAX_REPLAY: u64 = 32 * 1024 * 1024;
    file.take(MAX_REPLAY + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("cannot read UTF-8 replay {}", path.display()))?;
    ensure!(text.len() as u64 <= MAX_REPLAY, "replay file too large");
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

/// The language with its files, for the terminal. Broken files are reported.
fn open_language(languages: &mut Languages, locale: Option<&'static Locale>) -> Language {
    let locale = locale.unwrap_or_else(|| Language::default().locale());
    let (language, notices) = languages.open(locale);
    for notice in notices {
        eprintln!("{}", notice.text(language));
    }
    language
}

/// The arguments are read in order, but a refusal of an earlier one also has
/// to use the language of a later --lang.
fn spoken(args: impl Iterator<Item = OsString>) -> Language {
    let args = args.collect::<Vec<_>>();
    let named = args.windows(2).rev().find_map(|pair| {
        let flag = pair[0].to_str().filter(|flag| *flag == "--lang");
        flag.and_then(|_| Locale::named(pair[1].to_str()?))
    });
    named.map_or_else(Language::default, Locale::screen)
}

fn tutorial_allows_flag(arg: Option<&str>) -> bool {
    matches!(
        arg,
        Some(
            "--tutorial"
                | "--graphics"
                | "--web"
                | "--web-allow-remote"
                | "--lang"
                | "--data-dir"
                | "--save"
                | "--autosave"
                | "--replay"
                | "--replay-file"
        )
    )
}

fn main() -> Result<()> {
    let language = spoken(env::args_os());
    run(env::args_os().skip(1)).map_err(|e| compat::translate(e, language))
}

/// Start again as `crt --tutorial`, with a save beside that of the game.
fn run_tutorial(data_dir: &Path, locale: Option<&'static Locale>, save: &Path) -> Result<()> {
    let mut args: Vec<OsString> = vec!["--tutorial".into(), "--data-dir".into(), data_dir.into()];
    if let Some(locale) = locale {
        args.extend(["--lang".into(), locale.id.into()]);
    }
    args.extend([
        "--save".into(),
        mission::tutorial::save_path(Some(save)).into(),
    ]);
    run(args.into_iter())
}

fn run(args: impl Iterator<Item = OsString>) -> Result<()> {
    let mut command = Command::Play;
    let mut graphics = false;
    let mut web_addr = None;
    let mut lobby_addr = None;
    let mut lobby_dir: Option<PathBuf> = None;
    let mut max_users: Option<usize> = None;
    let mut lobby_motd: Option<String> = None;
    let mut lobby_secure_cookie = false;
    let mut lobby_guests = false;
    let mut lobby_mod_sets: Option<usize> = None;
    let mut web_allow_remote = false;
    #[cfg(feature = "graphics")]
    let mut title = true;
    let mut tutorial = false;
    // Every other option chooses another game.
    let mut tutorial_alone = true;
    // Whoever names more than files has played before.
    let mut newcomer = true;
    let mut locale: Option<&'static Locale> = None;
    let mut seed = None;
    let mut spawns = None;
    let mut survival = false;
    let mut campaign = false;
    let mut wandering_hordes = false;
    let mut random_npcs = false;
    let mut powers = mission::PowerOptions::default();
    let mut clock = mission::ClockStart::default();
    let mut new_world = worldgen::Flags::default();
    let mut ask_world = false;
    let mut injuries = false;
    let mut combat = false;
    let mut ranged = false;
    let mut ranged_kit = None;
    let mut wound = None;
    let mut hazard = None;
    let mut site = None;
    let mut quest_giver = None;
    let mut quest_id = None;
    let mut encounter = None;
    let mut sector = None;
    let mut expanded = false;
    let mut manual = false;
    let mut dangerous = false;
    let mut stats = SurvivorOptions::default();
    let mut creation = creation::Creation::default();
    let mut shelter_item = None;
    let mut kit = ShelterKit::Standard;
    let mut weapon_wear = None;
    let mut rules = None;
    let mut data_dir = None;
    let mut compatibility = compat::Options::default();
    let mut load_path = None;
    let mut save_path = None;
    let mut autosave_path = None;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        tutorial_alone &= tutorial_allows_flag(arg.to_str());
        newcomer &= matches!(
            arg.to_str(),
            Some("--campaign" | "--lang" | "--data-dir" | "--save" | "--autosave")
        );
        #[cfg(feature = "graphics")]
        {
            title &= matches!(
                arg.to_str(),
                Some("--graphics" | "--lang" | "--data-dir" | "--save" | "--autosave")
            );
        }
        let selected = match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{NAME}\n\n{HELP}");
                println!("  --web [HOST:PORT]  Create a character in the browser (default {}). Add --load PATH to resume.", web::DEFAULT_ADDR);
                println!("  --lobby [HOST:PORT] Create and resume characters by account (default {}, up to {} users).", web::DEFAULT_ADDR, web::MAX_LOBBY_USERS);
                println!("  --lobby-dir PATH   Account, morgue, and per-user save directory for --lobby (default crt-lobby).");
                println!("  --max-users N      Maximum concurrent WebSocket users for --lobby (1..={}, default {}).", web::MAX_LOBBY_USERS, web::DEFAULT_MAX_USERS);
                println!(
                    "  --lobby-motd TEXT  Message of the day displayed in the --lobby header."
                );
                println!("  --lobby-guests     Play without accounts. Temporary saves expire 30 minutes after disconnect.");
                println!("  --lobby-mod-sets N  Lists of mods that players can have loaded at once beside --mods (0..={}, default {}). 0 lets nobody choose mods.", web::MAX_PACKS, web::DEFAULT_PACKS);
                println!("  --lobby-secure-cookie  Mark --lobby session cookies Secure (use behind HTTPS/TLS).");
                println!("  --web-allow-remote  Allow --web or --lobby on a non-loopback IP. This provides no TLS.");
                #[cfg(feature = "graphics")]
                println!("  --graphics       Open the SDL title screen. Add --campaign or --load PATH to play directly.\n                   F1 settings, F2 language, F3 save slots, F4 more actions.\n                   Click a distant tile twice to walk. Right-click or Esc stops.\n                   Click adjacent people or vehicles. Right-click items or a known trap to inspect.");
                return Ok(());
            }
            Some("--web") => {
                ensure!(web_addr.is_none(), "--web can only be used once");
                let next_addr = args
                    .peek()
                    .and_then(|v| v.to_str())
                    .filter(|s| !s.is_empty() && !s.starts_with('-'))
                    .map(str::to_owned);
                let addr = if let Some(addr) = next_addr {
                    let _ = args.next();
                    addr
                } else {
                    web::DEFAULT_ADDR.to_owned()
                };
                web_addr = Some(
                    addr.parse::<std::net::SocketAddr>()
                        .with_context(|| format!("--web requires HOST:PORT, got {addr:?}"))?,
                );
                continue;
            }
            Some("--web-allow-remote") => {
                if web_allow_remote {
                    return Err(Notice::new(
                        "--web-allow-remote는 한 번만 지정할 수 있습니다",
                        "--web-allow-remote can only be used once",
                    )
                    .into());
                }
                web_allow_remote = true;
                continue;
            }
            Some("--lobby") => {
                ensure!(lobby_addr.is_none(), "--lobby can only be used once");
                let next_addr = args
                    .peek()
                    .and_then(|v| v.to_str())
                    .filter(|s| !s.is_empty() && !s.starts_with('-'))
                    .map(str::to_owned);
                let addr = if let Some(addr) = next_addr {
                    let _ = args.next();
                    addr
                } else {
                    web::DEFAULT_ADDR.to_owned()
                };
                lobby_addr = Some(
                    addr.parse::<std::net::SocketAddr>()
                        .with_context(|| format!("--lobby requires HOST:PORT, got {addr:?}"))?,
                );
                continue;
            }
            Some("--lobby-dir") => {
                lobby_dir = Some(PathBuf::from(
                    args.next().context("--lobby-dir requires a path")?,
                ));
                continue;
            }
            Some("--max-users") => {
                let raw = args.next().context("--max-users requires a number")?;
                let text = raw
                    .to_str()
                    .context("--max-users requires an ASCII integer")?;
                let parsed: usize = text.parse().with_context(|| {
                    format!(
                        "--max-users requires 1..={}, got {text:?}",
                        web::MAX_LOBBY_USERS
                    )
                })?;
                max_users = Some(parsed);
                continue;
            }
            Some("--lobby-motd") => {
                let raw = args.next().context("--lobby-motd requires text")?;
                let text = raw.to_str().context("--lobby-motd requires UTF-8 text")?;
                lobby_motd = Some(text.to_owned());
                continue;
            }
            Some("--lobby-guests") => {
                ensure!(!lobby_guests, "--lobby-guests can only be used once");
                lobby_guests = true;
                continue;
            }
            Some("--lobby-secure-cookie") => {
                lobby_secure_cookie = true;
                continue;
            }
            Some("--lobby-mod-sets") => {
                let raw = args.next().context("--lobby-mod-sets requires a number")?;
                let sets = raw.to_str().and_then(|text| text.parse().ok());
                let sets = sets.filter(|n| *n <= web::MAX_PACKS);
                lobby_mod_sets = Some(sets.with_context(|| {
                    format!("--lobby-mod-sets must be between 0 and {}", web::MAX_PACKS)
                })?);
                continue;
            }
            Some("-V" | "--version") => {
                println!("{NAME} {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--graphics") => {
                ensure!(
                    cfg!(feature = "graphics"),
                    "--graphics requires a build with --features graphics"
                );
                ensure!(!graphics, "--graphics can only be used once");
                graphics = true;
                continue;
            }
            Some("--data-dir") => {
                data_dir = Some(PathBuf::from(
                    args.next().context("--data-dir requires a path")?,
                ));
                continue;
            }
            Some("--list-mods") => Command::ListMods,
            Some("--list-world-options") => Command::ListWorldOptions,
            Some("--mod-info") => {
                let mut ids = compat::ids("--mod-info", args.next())?;
                ensure!(ids.len() == 1, "--mod-info requires one mod id");
                Command::ModInfo(ids.remove(0))
            }
            Some(flag @ ("--mods" | "--lua-mods")) => {
                let target = if flag == "--mods" {
                    &mut compatibility.mods
                } else {
                    &mut compatibility.lua
                };
                ensure!(target.is_none(), "{flag} can only be used once");
                *target = Some(compat::ids(flag, args.next())?);
                continue;
            }
            Some("--lua-training") => {
                ensure!(
                    !compatibility.lua_training,
                    "--lua-training can only be used once"
                );
                compatibility.lua_training = true;
                continue;
            }
            Some("--include-obsolete") => {
                ensure!(
                    !compatibility.obsolete,
                    "--include-obsolete can only be used once"
                );
                compatibility.obsolete = true;
                continue;
            }
            Some(
                flag @ ("--load" | "--save" | "--autosave" | "--mods-dir" | "--import-bn"
                | "--import-bn-world"),
            ) => {
                let target = match flag {
                    "--mods-dir" => &mut compatibility.root,
                    "--import-bn" | "--import-bn-world" => {
                        compatibility.world = flag == "--import-bn-world";
                        &mut compatibility.import
                    }
                    "--load" => &mut load_path,
                    "--autosave" => &mut autosave_path,
                    _ => &mut save_path,
                };
                ensure!(target.is_none(), "{flag} can only be used once");
                let path = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
                    .with_context(|| format!("{flag} requires a path"))?;
                *target = Some(PathBuf::from(path));
                continue;
            }
            Some("--lang") => {
                let name = args.next();
                locale = Some(
                    name.as_deref()
                        .and_then(|v| Locale::named(v.to_str()?))
                        .with_context(|| {
                            let ids = LOCALES.iter().map(|l| format!("{} {}", l.id, l.name));
                            let ids: Vec<_> = ids.collect();
                            format!("--lang requires ko or en, or one of: {}", ids.join(", "))
                        })?,
                );
                continue;
            }
            Some(flag @ ("--manual-pickup" | "--dangerous-pickups")) => {
                let enabled = if flag == "--manual-pickup" {
                    &mut manual
                } else {
                    &mut dangerous
                };
                ensure!(!*enabled, "{flag} can only be used once");
                *enabled = true;
                continue;
            }
            Some("--ranged") => {
                ensure!(!ranged, "--ranged can only be used once");
                ranged = true;
                continue;
            }
            Some("--ranged-kit") => {
                ensure!(ranged_kit.is_none(), "--ranged-kit can only be used once");
                let id = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|id| {
                        !id.is_empty() && !id.starts_with("--") && !id.chars().any(char::is_control)
                    })
                    .context("--ranged-kit requires a weapon id")?;
                ranged_kit = Some(id);
                continue;
            }
            Some("--combat") => {
                ensure!(!combat, "--combat can only be used once");
                combat = true;
                continue;
            }
            Some("--injuries") => {
                ensure!(!injuries, "--injuries can only be used once");
                injuries = true;
                continue;
            }
            Some("--quest-id") => {
                ensure!(quest_id.is_none(), "--quest-id can only be used once");
                let id = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .filter(|s| {
                        !s.is_empty() && !s.starts_with("--") && !s.chars().any(char::is_control)
                    })
                    .context("--quest-id requires a mission id")?;
                quest_id = Some(id);
                continue;
            }
            Some("--rules") => {
                if rules.is_some() {
                    return Err(Notice::new(
                        "--rules는 한 번만 쓸 수 있습니다",
                        "--rules can only be used once",
                    )
                    .into());
                }
                let release = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .filter(|s| !s.is_empty() && !s.starts_with("--"))
                    .ok_or_else(|| {
                        Notice::new(
                            "--rules에는 릴리스 번호가 필요합니다 (예: --rules 0.209.0)",
                            "--rules requires a release, for example --rules 0.209.0",
                        )
                    })?;
                const VERSION: &str = env!("CARGO_PKG_VERSION");
                let chosen = mission::CampaignRules::of_release(&release).ok_or_else(|| {
                    let release = release.escape_default();
                    Notice::new(
                        format!("규칙을 알 수 없는 릴리스입니다: {release}. 0.207.0부터 {VERSION}까지의 릴리스를 쓰세요"),
                        format!("no rules are known for release {release}. Name a release from 0.207.0 to {VERSION}"),
                    )
                })?;
                rules = Some(chosen);
                continue;
            }
            Some("--quest-giver") => {
                ensure!(quest_giver.is_none(), "--quest-giver can only be used once");
                let id = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .context("--quest-giver requires an NPC id")?;
                ensure!(
                    !id.is_empty() && !id.chars().any(char::is_control),
                    "invalid NPC id"
                );
                quest_giver = Some(id);
                continue;
            }
            Some("--site") => {
                ensure!(site.is_none(), "--site can only be used once");
                let id = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .context("--site requires a BN building id")?;
                ensure!(
                    !id.is_empty() && !id.chars().any(char::is_control),
                    "invalid building id"
                );
                site = Some(id);
                continue;
            }
            Some("--hazard") => {
                if hazard.replace(hazard::parse(args.next())?).is_some() {
                    return Err(Notice::new(
                        "--hazard는 한 번만 쓸 수 있습니다",
                        "--hazard can only be used once",
                    )
                    .into());
                }
                continue;
            }
            Some("--wound") => {
                ensure!(wound.is_none(), "--wound can only be used once");
                let text = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .context("--wound requires PART:TYPE:DAMAGE")?;
                wound = Some(
                    text.parse::<Wound>()
                        .context("--wound requires PART:TYPE:DAMAGE")?,
                );
                continue;
            }
            Some("--new-world") => {
                ensure!(!ask_world, "--new-world can only be used once");
                ask_world = true;
                continue;
            }
            Some("--world-name") => {
                new_world.name(args.next())?;
                continue;
            }
            Some("--world-option") => {
                new_world.option(args.next())?;
                continue;
            }
            Some(flag @ ("--start-day" | "--start-hour" | "--season-days")) => {
                let number = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .and_then(|v| v.parse::<u16>().ok())
                    .with_context(|| format!("{flag} requires an unsigned integer"))?;
                let duplicate = match flag {
                    "--start-day" => clock.day.replace(number).is_some(),
                    "--start-hour" => clock
                        .hour
                        .replace(number.try_into().context("invalid starting hour")?)
                        .is_some(),
                    _ => clock
                        .season_days
                        .replace(number.try_into().context("invalid season length")?)
                        .is_some(),
                };
                ensure!(!duplicate, "{flag} can only be used once");
                continue;
            }
            Some("--character-info") => Command::Character(creation::Query::Profile),
            Some("--list-professions") => Command::Character(creation::Query::Professions),
            Some("--list-start-locations") => Command::Character(creation::Query::Locations),
            Some("--list-scenarios") => Command::Character(creation::Query::Scenarios),
            Some("--list-traits") => Command::Character(creation::Query::Traits),
            Some("--list-skills") => Command::Character(creation::Query::Skills),
            Some(
                flag @ ("--scenario" | "--profession" | "--age" | "--start-location" | "--trait"
                | "--skill" | "--intelligence" | "--perception"),
            ) => {
                creation.parse(flag, args.next())?;
                continue;
            }
            Some(flag @ ("--female" | "--freeform")) => {
                creation.parse(flag, None)?;
                continue;
            }
            Some("--augmentation-kit") => {
                ensure!(
                    !powers.augmentation_kit,
                    "--augmentation-kit can only be used once"
                );
                powers.augmentation_kit = true;
                continue;
            }
            Some("--active-mutation") => {
                let id = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .context("--active-mutation requires a BN id")?;
                powers.active_mutations.add(&id)?;
                continue;
            }
            Some("--smart-purifier") => {
                ensure!(
                    !powers.smart_purifier,
                    "--smart-purifier can only be used once"
                );
                powers.smart_purifier = true;
                continue;
            }
            Some("--mutation-kit") => {
                ensure!(!powers.mutation_kit, "--mutation-kit can only be used once");
                powers.mutation_kit = true;
                continue;
            }
            Some("--implant-kit") => {
                ensure!(!powers.surgery_kit, "choose one surgery kit");
                powers.surgery_kit = true;
                powers.implants = true;
                continue;
            }
            Some("--surgery-kit") => {
                ensure!(!powers.surgery_kit, "--surgery-kit can only be used once");
                powers.surgery_kit = true;
                continue;
            }
            Some("--magical-nights") => {
                ensure!(
                    !powers.magical_nights,
                    "--magical-nights can only be used once"
                );
                powers.magical_nights = true;
                powers.spell_progression = true;
                powers.arcana = true;
                powers.spell_effects = true;
                continue;
            }
            Some("--wandering-hordes") => {
                ensure!(
                    !wandering_hordes,
                    "--wandering-hordes can only be used once"
                );
                wandering_hordes = true;
                continue;
            }
            Some("--tutorial") => {
                ensure!(!tutorial, "--tutorial can only be used once");
                tutorial = true;
                continue;
            }
            Some("--random-npcs") => {
                ensure!(!random_npcs, "--random-npcs can only be used once");
                random_npcs = true;
                continue;
            }
            Some("--campaign") => {
                ensure!(!campaign, "--campaign can only be used once");
                campaign = true;
                continue;
            }
            Some("--survival") => {
                ensure!(!survival, "--survival can only be used once");
                survival = true;
                continue;
            }
            Some("--weapon-wear") => {
                ensure!(weapon_wear.is_none(), "--weapon-wear can only be used once");
                weapon_wear = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("normal") => WeaponWear::Normal,
                    Some("always") => WeaponWear::Always,
                    Some("off") => WeaponWear::Off,
                    _ => bail!("--weapon-wear requires normal, always or off"),
                });
                continue;
            }
            Some(flag @ ("--armor-kit" | "--water-kit")) => {
                let choice = if flag == "--armor-kit" {
                    ShelterKit::Armor
                } else {
                    ShelterKit::Water
                };
                ensure!(kit != choice, "{flag} can only be used once");
                ensure!(
                    kit == ShelterKit::Standard,
                    "choose either --water-kit or --armor-kit"
                );
                kit = choice;
                continue;
            }
            Some(flag @ ("--item-info" | "--shelter-item")) => {
                let id = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .filter(|id| {
                        !id.is_empty() && !id.starts_with("--") && !id.chars().any(char::is_control)
                    })
                    .with_context(|| format!("{flag} requires a BN item id"))?;
                if flag == "--shelter-item" {
                    ensure!(
                        shelter_item.is_none(),
                        "--shelter-item can only be used once"
                    );
                    shelter_item = Some(id);
                    continue;
                }
                Command::ItemInfo(id)
            }
            Some(flag @ ("--strength" | "--dexterity" | "--melee" | "--stamina")) => {
                match flag {
                    "--strength" => number(&mut stats.strength, flag, args.next())?,
                    "--dexterity" => number(&mut stats.dexterity, flag, args.next())?,
                    "--melee" => number(&mut stats.melee, flag, args.next())?,
                    _ => number(&mut stats.stamina, flag, args.next())?,
                }
                continue;
            }
            Some("--seed") => {
                ensure!(seed.is_none(), "--seed can only be used once");
                let value = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .context("--seed requires an unsigned integer or random")?;
                seed = Some(if value == "random" {
                    RandomState::new().hash_one(())
                } else {
                    value
                        .parse::<u64>()
                        .context("--seed requires a 64-bit unsigned integer or random")?
                });
                continue;
            }
            Some("--list-items") => Command::ListItems,
            Some("--list-constructions") => Command::ListConstructions,
            Some("--list-recipes") => Command::ListRecipes,
            Some("--list-monsters") => Command::ListMonsters,
            Some("--list-vehicles") => Command::Garage(garage::Query::Models(None)),
            Some("--list-vehicle-parts") => Command::Garage(garage::Query::Parts(None)),
            Some("--list-vehicle-groups") => Command::Garage(garage::Query::Groups(None)),
            Some("--list-npcs") => Command::Residents(residents::Query::Npcs(None)),
            Some("--list-missions") => Command::Residents(residents::Query::Missions(None)),
            Some("--audit-missions") => Command::AuditMissions(None),
            Some("--list-factions") => Command::Residents(residents::Query::Factions(None)),
            Some("--expanded") => {
                ensure!(!expanded, "--expanded can only be used once");
                expanded = true;
                continue;
            }
            Some(
                flag @ ("--construction-info"
                | "--recipe-info"
                | "--monster-info"
                | "--vehicle-info"
                | "--vehicle-part-info"
                | "--vehicle-group-info"
                | "--npc-info"
                | "--mission-info"
                | "--audit-mission"
                | "--faction-info"
                | "--encounter"
                | "--sector"),
            ) => {
                let id = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|id| {
                        !id.is_empty() && !id.starts_with("--") && !id.chars().any(char::is_control)
                    })
                    .with_context(|| format!("{flag} requires an id"))?;
                if flag == "--sector" {
                    ensure!(sector.is_none(), "--sector can only be used once");
                    sector = Some(id);
                    continue;
                }
                if flag == "--encounter" {
                    ensure!(encounter.is_none(), "--encounter can only be used once");
                    encounter = Some(id);
                    continue;
                }
                match flag {
                    "--construction-info" => Command::ConstructionInfo(id),
                    "--recipe-info" => Command::RecipeInfo(id),
                    "--vehicle-info" => Command::Garage(garage::Query::Models(Some(id))),
                    "--vehicle-part-info" => Command::Garage(garage::Query::Parts(Some(id))),
                    "--vehicle-group-info" => Command::Garage(garage::Query::Groups(Some(id))),
                    "--npc-info" => Command::Residents(residents::Query::Npcs(Some(id))),
                    "--faction-info" => Command::Residents(residents::Query::Factions(Some(id))),
                    "--mission-info" => Command::Residents(residents::Query::Missions(Some(id))),
                    "--audit-mission" => Command::AuditMissions(Some(id)),
                    _ => Command::MonsterInfo(id),
                }
            }
            Some("--list-maps") => Command::ListMaps,
            Some("--list-sites") => Command::ListSites,
            Some("--spawns") => {
                ensure!(spawns.is_none(), "--spawns can only be used once");
                spawns = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("map") => SpawnFormat::Map,
                    Some("json") => SpawnFormat::Json,
                    _ => bail!("--spawns requires map or json"),
                });
                continue;
            }
            Some("--mapgen") => Command::Mapgen(
                args.next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|id| !id.is_empty() && !id.starts_with("--"))
                    .context("--mapgen requires a map id. Use --list-maps")?,
            ),
            Some("--overmap") => Command::Overmap,
            Some("--route") => Command::Route,
            Some("--demo") => Command::Demo,
            Some("--check-data") => Command::CheckData,
            Some("--replay-file") => {
                let path = args.next().context("--replay-file requires a path")?;
                Command::Replay(replay_file(Path::new(&path))?)
            }
            Some("--replay") => Command::Replay(
                args.next()
                    .and_then(|v| v.into_string().ok())
                    .context("--replay requires keys")?,
            ),
            _ => bail!("unknown argument {arg:?}. See crt --help"),
        };
        ensure!(
            matches!(command, Command::Play),
            "choose one of --check-data, --audit-mission, --audit-missions, --list-items, --item-info, --list-recipes, --recipe-info, --list-constructions, --construction-info, --list-monsters, --monster-info, --list-maps, --list-sites, --mapgen, --overmap, --route, --demo, --replay or --replay-file"
        );
        command = selected;
    }

    ensure!(
        !compatibility.lua_training
            || (campaign
                && site.is_none()
                && creation.is_empty()
                && load_path.is_none()
                && compatibility.import.is_none()
                && compatibility
                    .lua
                    .as_ref()
                    .is_some_and(|ids| ids.iter().any(|id| id == "lua_special_attack_demo"))),
        "--lua-training requires a new valley --campaign with --lua-mods lua_special_attack_demo"
    );
    if tutorial {
        if !tutorial_alone {
            return Err(Notice::new(
                "--tutorial은 --graphics, --web, --web-allow-remote, --lang, --data-dir, --save, --autosave, --replay와만 함께 씁니다",
                "--tutorial only takes --graphics, --web, --web-allow-remote, --lang, --data-dir, --save, --autosave and --replay",
            )
            .into());
        }
        campaign = true;
        survival = true;
    }
    if compatibility.import.is_some() {
        powers.implants = true;
        ensure!(
            !compatibility.world
                || (site.is_none()
                    && hazard.is_none()
                    && quest_giver.is_none()
                    && quest_id.is_none()
                    && !powers.surgery_kit
                    && !powers.augmentation_kit
                    && !powers.smart_purifier
                    && !powers.mutation_kit
                    && powers.active_mutations.is_empty()),
            "--import-bn-world cannot add a site, mission, hazard or supplies"
        );
        let preview = matches!(command, Command::Character(creation::Query::Profile));
        ensure!(
            preview || matches!(command, Command::Play | Command::Replay(_)),
            "--import-bn requires play, --replay or --character-info"
        );
        ensure!(load_path.is_none() && creation.is_empty() && stats == SurvivorOptions::default()
            && clock == mission::ClockStart::default() && ranged_kit.is_none()
            && shelter_item.is_none() && kit == ShelterKit::Standard && wound.is_none(),
            "--import-bn cannot be combined with --load, creation, survivor, clock, kit or wound options");
        if !preview {
            campaign = true;
        }
    }
    if rules.is_some() {
        if load_path.is_some() {
            return Err(Notice::new(
                "저장 파일은 시작할 때의 규칙을 유지합니다. --rules를 --load와 함께 쓰지 마세요",
                "a saved game keeps its rules. Omit --rules with --load",
            )
            .into());
        }
        if compatibility.import.is_some() {
            return Err(Notice::new(
                "BN에서 가져온 캠페인은 최신 규칙을 씁니다. --rules를 --import-bn, --import-bn-world와 함께 쓰지 마세요",
                "a BN import plays by the newest rules. Omit --rules with --import-bn and --import-bn-world",
            )
            .into());
        }
        if !campaign {
            return Err(Notice::new(
                "--rules는 새 --campaign에만 쓸 수 있습니다",
                "--rules requires a new --campaign",
            )
            .into());
        }
    }
    ensure!(
        compatibility.lua.is_none()
            || (matches!(command, Command::Play | Command::Replay(_))
                && (campaign
                    || survival
                    || web_addr.is_some()
                    || lobby_addr.is_some()
                    || encounter.is_some()
                    || load_path.is_some())),
        "--lua-mods requires a survivor in play or --replay"
    );
    ensure!(
        !graphics || matches!(command, Command::Play),
        "--graphics requires interactive play"
    );
    ensure!(
        web_addr.is_none() || matches!(command, Command::Play),
        "--web requires interactive play"
    );
    ensure!(
        !(web_addr.is_some() && lobby_addr.is_some()),
        "choose either --web or --lobby"
    );
    ensure!(
        !(graphics && web_addr.is_some()),
        "choose either --web or --graphics"
    );
    ensure!(
        !(graphics && lobby_addr.is_some()),
        "choose either --lobby or --graphics"
    );
    ensure!(
        lobby_addr.is_none() || matches!(command, Command::Play),
        "--lobby requires interactive play"
    );
    if lobby_addr.is_none() {
        ensure!(
            lobby_dir.is_none()
                && max_users.is_none()
                && lobby_motd.is_none()
                && lobby_mod_sets.is_none()
                && !lobby_secure_cookie
                && !lobby_guests,
            "--lobby-dir, --max-users, --lobby-motd, --lobby-guests, --lobby-mod-sets and --lobby-secure-cookie require --lobby"
        );
    } else {
        ensure!(
            load_path.is_none() && save_path.is_none() && autosave_path.is_none(),
            "--lobby manages per-user saves under --lobby-dir; omit --load, --save and --autosave"
        );
    }
    if let Some(n) = max_users {
        ensure!(
            (1..=web::MAX_LOBBY_USERS).contains(&n),
            "--max-users must be between 1 and {}",
            web::MAX_LOBBY_USERS
        );
    }
    let (web_addr, lobby_bind) = if lobby_addr.is_some() {
        (
            None,
            web::WebBind::from_lobby_cli(lobby_addr, web_allow_remote)?,
        )
    } else {
        (web::WebBind::from_cli(web_addr, web_allow_remote)?, None)
    };
    ensure!(
        !lobby_guests
            || lobby_secure_cookie
            || lobby_addr.is_some_and(|addr| addr.ip().is_loopback()),
        "non-loopback --lobby-guests requires --lobby-secure-cookie behind HTTPS"
    );
    ensure!(
        spawns.is_none() || matches!(command, Command::Mapgen(_)),
        "--spawns requires --mapgen ID"
    );
    ensure!(
        !expanded || matches!(command, Command::ListMaps),
        "--expanded requires --list-maps"
    );
    ensure!(
        campaign || clock == mission::ClockStart::default(),
        "--start-day, --start-hour and --season-days require --campaign"
    );
    clock.check()?;
    if ask_world {
        let elsewhere = graphics || web_addr.is_some() || lobby_bind.is_some();
        let resumed = load_path.is_some() || compatibility.import.is_some();
        if elsewhere || resumed || !matches!(command, Command::Play) {
            return Err(Notice::new(
                "--new-world는 터미널에서 새 게임을 시작할 때만 쓸 수 있습니다",
                "--new-world only starts a new game in the terminal",
            )
            .into());
        }
        // The pages always lead to a campaign.
        campaign = true;
    }
    if !new_world.is_empty() && (!campaign || compatibility.import.is_some()) {
        return Err(Notice::new(
            "--world-name과 --world-option은 새 --campaign에만 쓸 수 있습니다",
            "--world-name and --world-option require a new --campaign",
        )
        .into());
    }
    let mut new_world = new_world.setup.checked()?;
    ensure!(
        powers.is_empty()
            || campaign
            || (compatibility.import.is_some()
                && matches!(command, Command::Character(creation::Query::Profile))
                && !powers.augmentation_kit
                && !powers.surgery_kit
                && !powers.smart_purifier && !powers.mutation_kit && powers.active_mutations.is_empty()),
        "--augmentation-kit, --mutation-kit, --smart-purifier, --active-mutation, --surgery-kit and --magical-nights require --campaign"
    );
    ensure!(
        quest_giver.is_none() || campaign,
        "--quest-giver requires --campaign"
    );
    ensure!(
        quest_id.is_none() || (campaign && site.is_none()),
        "--quest-id requires --campaign without --site"
    );
    ensure!(
        !wandering_hordes || campaign && load_path.is_none() && !compatibility.world,
        "--wandering-hordes requires a new --campaign without --load or --import-bn-world"
    );
    ensure!(
        !random_npcs || campaign && load_path.is_none() && !compatibility.world,
        "--random-npcs requires a new --campaign without --load or --import-bn-world"
    );
    ensure!(site.is_none() || campaign, "--site requires --campaign");
    if campaign {
        ensure!(
            matches!(
                command,
                Command::Play | Command::Replay(_) | Command::Overmap
            ),
            "--campaign is only available for play, --overmap or --replay"
        );
        ensure!(
            load_path.is_none() && sector.is_none() && encounter.is_none(),
            "--campaign cannot be combined with --load, --sector or --encounter"
        );
        survival = true;
    }
    if sector.is_some() {
        ensure!(load_path.is_none(), "--load restores its own sector");
        ensure!(
            survival && encounter.is_none(),
            "--sector requires --survival without --encounter"
        );
    }
    if encounter.is_some() {
        ensure!(load_path.is_none(), "--load restores its own encounter");
        ensure!(
            matches!(command, Command::Play | Command::Replay(_)),
            "--encounter is only available for play or --replay"
        );
        ensure!(
            shelter_item.is_none() && kit == ShelterKit::Standard,
            "--encounter does not use shelter supplies"
        );
        survival = true;
    }
    ensure!(
        ranged_kit.is_none() || survival,
        "--ranged-kit requires --survival or --encounter"
    );
    ensure!(
        !ranged || survival || matches!(command, Command::ItemInfo(_)),
        "--ranged requires --survival, --encounter or --item-info"
    );
    if hazard.is_some() && !campaign {
        return Err(Notice::new(
            "--hazard는 --campaign과 함께 써야 합니다",
            "--hazard requires --campaign",
        )
        .into());
    }
    let ranged = campaign || ranged || ranged_kit.is_some();
    let combat = combat || ranged;
    let inspect = matches!(command, Command::ItemInfo(_) | Command::MonsterInfo(_));
    ensure!(
        !combat || survival || inspect,
        "--combat requires --survival, --encounter, --item-info or --monster-info"
    );
    let injury_start =
        (injuries || wound.is_some() || (combat && survival)).then_some(InjuryStart { wound });
    let query = if let Command::Character(query) = command {
        Some(query)
    } else {
        None
    };
    let explicit_scenario = creation.has_scenario();
    let mut character = creation.finish(&stats, campaign, query)?;
    if query.is_none()
        && campaign
        && explicit_scenario
        && rules
            .unwrap_or_default()
            .wave()
            .is_some_and(crt_core::Wave::applies_cli_scenario_start)
    {
        if let Some(options) = character.as_mut() {
            options.map_start = true;
        }
    }
    ensure!(
        query.is_none() || (!survival && !manual && stats.stamina.is_none()),
        "character queries do not start a mission or set stamina"
    );
    let custom_stats = stats != SurvivorOptions::default();
    ensure!(
        load_path.is_none() || (seed.is_none() && !survival && !combat && injury_start.is_none() && !custom_stats && shelter_item.is_none() && kit == ShelterKit::Standard && weapon_wear.is_none() && !manual && !dangerous),
        "--load restores its own seed, mode and survivor. Omit --seed, --survival, --ranged, --ranged-kit, --combat, --injuries, --wound, --shelter-item, --water-kit, --armor-kit, --weapon-wear, pickup and survivor options"
    );
    ensure!(
        injury_start.is_none() || survival,
        "--injuries and --wound require --survival or --encounter"
    );
    ensure!(
        weapon_wear.is_none() || survival,
        "--weapon-wear requires --survival"
    );
    let weapon_wear = weapon_wear.unwrap_or_default();
    if kit != ShelterKit::Standard {
        let flag = if kit == ShelterKit::Water {
            "--water-kit"
        } else {
            "--armor-kit"
        };
        ensure!(survival, "{flag} requires --survival");
        ensure!(
            shelter_item.is_none(),
            "choose either {flag} or --shelter-item"
        );
    }
    ensure!(
        !dangerous || (manual && survival),
        "--dangerous-pickups requires --survival and --manual-pickup"
    );
    ensure!(
        !manual
            || !matches!(
                command,
                Command::Mapgen(_)
                    | Command::ListMaps
                    | Command::ListSites
                    | Command::Garage(_)
                    | Command::Residents(_)
                    | Command::AuditMissions(_)
                    | Command::ListItems
                    | Command::ItemInfo(_)
                    | Command::ListConstructions
                    | Command::ConstructionInfo(_)
                    | Command::ListRecipes
                    | Command::RecipeInfo(_)
                    | Command::ListMonsters
                    | Command::MonsterInfo(_)
            ),
        "--manual-pickup requires a mission"
    );
    // BN keeps AUTO_PICKUP in the user profile. A world import uses its off default.
    let pickup = if dangerous {
        PickupMode::Dangerous
    } else if manual || compatibility.world {
        PickupMode::Manual
    } else {
        PickupMode::Automatic
    };
    let shelter_item = shelter_item.as_deref();
    ensure!(
        survival || shelter_item.is_none(),
        "--shelter-item requires --survival"
    );
    ensure!(
        survival || !custom_stats || query == Some(creation::Query::Profile),
        "--strength, --dexterity, --melee and --stamina require --survival"
    );
    ensure!(
        (save_path.is_none() && load_path.is_none() && autosave_path.is_none())
            || matches!(command, Command::Play | Command::Replay(_)),
        "--save and --load are only available for play or --replay, as is --autosave"
    );
    // It serves every message before the data is read.
    let language = locale.map_or_else(Language::default, Locale::screen);
    let data_dir = data_dir.unwrap_or_else(default_data_dir);
    if matches!(command, Command::ListMods | Command::ModInfo(_)) {
        ensure!(
            seed.is_none() && !survival && !manual,
            "mod queries do not start a mission"
        );
        return compatibility.describe(
            &data_dir,
            match &command {
                Command::ModInfo(id) => Some(id),
                _ => None,
            },
            language,
        );
    }
    if matches!(command, Command::ListWorldOptions) {
        ensure!(
            seed.is_none() && !survival && !manual,
            "--list-world-options does not start a mission"
        );
        let choice = compatibility.choose(&data_dir, None, language)?;
        let under = match &choice.plan {
            Some(plan) => plan.options()?,
            None => Default::default(),
        };
        let lines = worldgen::describe(&under, language);
        print_ids(lines.iter().map(String::as_str))?;
        return Ok(());
    }
    if survival {
        ensure!(
            !matches!(
                command,
                Command::Mapgen(_)
                    | Command::ListMaps
                    | Command::ListSites
                    | Command::Garage(_)
                    | Command::Residents(_)
                    | Command::AuditMissions(_)
                    | Command::ListItems
                    | Command::ItemInfo(_)
                    | Command::ListConstructions
                    | Command::ConstructionInfo(_)
                    | Command::ListRecipes
                    | Command::RecipeInfo(_)
                    | Command::ListMonsters
                    | Command::MonsterInfo(_)
            ),
            "--survival is only available for valley missions and encounters"
        );
        seed.get_or_insert(42);
    } else if matches!(command, Command::Overmap) {
        seed.get_or_insert(0);
    }
    #[cfg(feature = "graphics")]
    if graphics && title {
        return graphics::title::run(
            &data_dir,
            locale,
            save_path.as_deref(),
            autosave_path.as_deref(),
        );
    }
    let mut saved = load_path
        .as_deref()
        .map(|path| checkpoint::load(path).with_context(|| format!("loading {}", path.display())))
        .transpose()?;
    if ask_world {
        let mut languages = Languages::new(&data_dir, None);
        let language = open_language(&mut languages, locale);
        let made = worldgen::ask(
            &mut compatibility,
            new_world,
            &data_dir,
            language,
            languages,
        )?;
        let Some((setup, language)) = made else {
            return Ok(());
        };
        new_world = setup;
        locale = Some(language.locale());
    }
    if newcomer {
        let save = save_path.as_deref().unwrap_or(Path::new("crt-save.json"));
        let known = save.exists() || autosave_path.as_ref().is_some_and(|path| path.exists());
        if !known && terminal::offers_tutorial(save, language)? {
            return run_tutorial(&data_dir, locale, save);
        }
    }
    if tutorial && matches!(command, Command::Play) {
        // The progress is kept without being asked for a file.
        let path = save_path.get_or_insert_with(|| mission::tutorial::save_path(None));
        if path.try_exists()? {
            let loaded = checkpoint::load(path)?;
            if !loaded.tutorial && !loaded.first_tutorial() {
                return Err(Notice::new(
                    format!(
                        "{}에는 튜토리얼이 아닌 저장 게임이 있습니다. 다른 파일을 선택하세요",
                        path.display()
                    ),
                    format!(
                        "{} holds a game that is not the tutorial. Choose another file",
                        path.display()
                    ),
                )
                .into());
            }
            saved = Some(loaded);
        } else if Path::new(mission::tutorial::FIRST_SAVE).exists() {
            mission::tutorial::tell_new(language);
        }
    }
    if saved
        .as_ref()
        .is_some_and(checkpoint::Checkpoint::first_tutorial)
    {
        mission::tutorial::tell_new(language);
        let old = if tutorial {
            save_path.take()
        } else {
            load_path.take()
        };
        // The old file stays as it is, whatever file the player named.
        if save_path.is_none() || save_path == old {
            save_path = Some(mission::tutorial::save_path(old.as_deref()));
        }
        autosave_path = autosave_path.filter(|path| Some(path) != old.as_ref());
        saved = None;
        tutorial = true;
        campaign = true;
    }
    let choice = compatibility.choose(&data_dir, saved.as_ref(), language)?;
    if matches!(
        command,
        Command::Replay(_) | Command::Play | Command::Demo | Command::Overmap
    ) {
        choice.print(&compatibility, language);
    }
    let plan = choice.plan;
    let load_maps = || match &plan {
        Some(plan) => {
            let pair = plan.load_with_maps()?;
            compat::check_core(&pair.0, &data_dir)?;
            Ok(pair)
        }
        None => Catalog::load_with_maps(&data_dir).context(DATA_HINT),
    };
    let load_start_maps = || compat::start_maps(&data_dir, plan.as_ref());
    if let Some(lobby_bind) = lobby_bind {
        let (mut data, maps) = load_start_maps()?;
        data.enable_implant_rules();
        let data = ManuallyDrop::new(data);
        let maps = ManuallyDrop::new(maps);
        let lobby_config = web::LobbyConfig {
            compatibility: compatibility.setup(&data, plan.as_ref(), None)?,
            mods: compatibility
                .index(&compatibility.directory(&data_dir)?, language)
                .ok(),
            mod_sets: lobby_mod_sets.unwrap_or(web::DEFAULT_PACKS),
            plan: plan.clone(),
            roots: web::StaticRoots::from_data_dir(&data_dir),
            allowed_hosts: web::AllowedHosts::from_env(),
            languages: Languages::new(&data_dir, plan.as_ref()),
            locale,
            lobby_dir: lobby_dir.unwrap_or_else(|| {
                if lobby_guests {
                    env::temp_dir()
                } else {
                    PathBuf::from("crt-lobby")
                }
            }),
            guest_idle: lobby_guests.then_some(std::time::Duration::from_secs(30 * 60)),
            max_users: max_users.unwrap_or(web::DEFAULT_MAX_USERS),
            motd: lobby_motd.unwrap_or_default(),
            secure_cookie: lobby_secure_cookie,
        };
        return web::serve_lobby(lobby_bind, &data, &maps, &data_dir, lobby_config);
    }
    let load = || match &plan {
        Some(plan) => {
            let catalog = plan.load_for_mission()?;
            compat::check_core(&catalog, &data_dir)?;
            Ok(catalog)
        }
        None => Catalog::load_for_mission(&data_dir).context(DATA_HINT),
    };
    let start = |data: &Catalog| Start {
        scenario_world: false,
        loose_guns: false,
        loose_magazines: false,
        loose_cells: false,
        unpacked: false,
        reject_overfilled_guns: false,
        tutorial: None,
        campaign,
        campaign_rules: rules.unwrap_or_default(),
        wandering_hordes,
        random_npcs,
        frontier_spawns: None,
        powers,
        hazard,
        site: site.as_deref(),
        bn_import: None,
        quest_id: quest_id.as_deref(),
        quest_giver: quest_giver.as_deref(),
        character: character.as_ref(),
        clock,
        seed,
        encounter: encounter.as_deref(),
        sector: sector.as_deref(),
        survivor: survival.then(|| stats.resolve(data)),
        shelter_item,
        pickup,
        kit,
        weapon_wear,
        injury_start,
        combat,
        ranged,
        ranged_kit: ranged_kit.as_deref(),
        single_layers: false,
    };
    match command {
        Command::Garage(query) => {
            ensure!(seed.is_none(), "vehicle queries do not take a seed");
            query.run(load()?.vehicle_catalog()?)?;
        }
        Command::AuditMissions(selected) => {
            let (data, maps) = load_start_maps()?;
            let setup = compatibility.setup(&data, plan.as_ref(), None)?;
            residents::audit::run(&data, &maps, seed.unwrap_or(42), setup, selected.as_deref())?;
        }
        Command::Residents(query) => {
            ensure!(seed.is_none(), "NPC and mission queries do not take a seed");
            query.run(load()?.community_catalog()?)?;
        }
        Command::ListConstructions => {
            ensure!(seed.is_none(), "--list-constructions does not take a seed");
            let data = load()?;
            print_ids(
                data.constructions()
                    .map(|c| c.id.as_str())
                    .chain(data.takedowns().map(|t| t.id.as_str())),
            )?;
            let excluded = data.excluded_builds().count();
            eprintln!(
                "{}",
                if language.korean() {
                    format!("건설 {excluded}개는 아직 지원하지 않습니다.")
                } else {
                    format!("{excluded} constructions are not supported yet.")
                }
            );
        }
        Command::ConstructionInfo(id) => {
            ensure!(seed.is_none(), "--construction-info does not take a seed");
            let data = load()?;
            let (mut value, requirements) = if let Some(plan) = data.takedown(&id) {
                (serde_json::to_value(plan)?, &plan.requirements)
            } else if let Some(row) = data.excluded_builds().find(|row| row.id == id) {
                let text = compat::excluded_text(&id, language);
                anyhow::bail!("{text} ({})", row.handler);
            } else {
                let plan = data
                    .construction(&id)
                    .with_context(|| format!("unknown construction {id}"))?;
                (serde_json::to_value(plan)?, &plan.requirements)
            };
            value["requirements"] =
                serde_json::to_value(data.recipe_catalog()?.resolve(requirements)?)?;
            if let Some(plan) = data.construction(&id) {
                value["needs_diggable"] = plan.rules.needs_diggable.into();
                value["dark_craftable"] = plan.rules.dark_craftable.into();
                value["deny_flags"] = serde_json::to_value(&plan.rules.deny_flags)?;
                value["keep_items"] = plan.rules.keep_items.into();
                value["byproducts"] = plan.rules.byproducts.clone().unwrap_or_default();
            }
            println!("{value}");
        }
        Command::ListMods | Command::ModInfo(_) | Command::ListWorldOptions => {
            unreachable!("handled above")
        }
        Command::Character(query) => {
            if compatibility.import.is_some() {
                ensure!(seed.is_none(), "BN profile previews do not use a seed");
                let mut catalog = if compatibility.world {
                    load_maps()?.0
                } else {
                    load()?
                };
                powers.load(
                    &mut catalog,
                    &data_dir,
                    plan.as_ref().and_then(|p| p.root("MagicalNights")),
                )?;
                powers.load_teachers(
                    &mut catalog,
                    &data_dir,
                    plan.as_ref().and_then(|p| p.root("MagicalNights")),
                )?;
                compatibility.add_artifacts(&mut catalog, None)?;
                let save = compatibility.read_import(&catalog)?;
                let mut report = serde_json::to_value(&save)?;
                if let Some(info) = save.as_ref().and_then(crt_core::BnSave::world_info) {
                    report["nearby"] = info;
                }
                println!("{report}");
            } else {
                let selected = plan.as_ref().map(|_| load()).transpose()?;
                query.run(&data_dir, selected.as_ref(), character.as_ref(), seed)?;
            }
        }
        Command::ListRecipes | Command::RecipeInfo(_) => {
            let flag = if matches!(command, Command::ListRecipes) {
                "--list-recipes"
            } else {
                "--recipe-info"
            };
            ensure!(seed.is_none(), "{flag} does not take a seed");
            let selected;
            let vanilla;
            let recipes = if plan.is_some() {
                selected = load()?;
                selected.recipe_catalog()?
            } else {
                vanilla = crt_core::crafting::RecipeCatalog::load(&data_dir)?;
                &vanilla
            };
            if let Command::RecipeInfo(id) = command {
                let record = recipes
                    .get(&id)
                    .with_context(|| format!("unknown recipe {id}"))?;
                println!("{}", serde_json::to_string(record)?);
            } else {
                print_ids(recipes.recipes.keys().map(String::as_str))?;
            }
        }
        Command::ListMonsters => {
            ensure!(seed.is_none(), "--list-monsters does not take a seed");
            print_ids(load()?.monster_definitions().map(|def| def.id.as_str()))?;
        }
        Command::MonsterInfo(id) => {
            ensure!(seed.is_none(), "--monster-info does not take a seed");
            let data = load()?;
            let def = data
                .monster_definition(&id)
                .with_context(|| format!("unknown concrete monster {id:?}. Use --list-monsters"))?;
            let mut fields = serde_json::to_value(def)?;
            fields["attitude"] = serde_json::to_value(def.attitude())?;
            if combat {
                let stats = &def.combat;
                fields["combat"] = serde_json::json!({
                    "melee_skill":stats.melee_skill,"dodge":stats.dodge,"size_penalty":stats.size_penalty,
                    "melee_damage":stats.melee_damage,"zapback":stats.zapback,"acid_splash":stats.acid_splash,
                    "can_bleed":stats.can_bleed,
                    "resistance":type_values(|kind|stats.resistance(kind)),
                    "immune":DamageType::ALL.into_iter().filter(|&kind|stats.immune(kind)).collect::<Vec<_>>(),
                });
            }
            println!("{}", serde_json::to_string_pretty(&fields)?);
        }
        Command::ListItems => {
            ensure!(seed.is_none(), "--list-items does not take a seed");
            print_ids(load()?.item_ids())?;
        }
        Command::ItemInfo(id) => {
            ensure!(seed.is_none(), "--item-info does not take a seed");
            let data = load()?;
            let item = data
                .item_kind(&id)
                .with_context(|| format!("unknown concrete item {id:?}. Use --list-items"))?;
            let mut fields = serde_json::to_value(data.definition_for_item(item))?;
            if let Some(stats) = data.food_stats(item) {
                fields["food"] = serde_json::to_value(stats)?;
                fields["food"]["effective_kcal"] = stats.effective_kcal().into();
            }
            let weapon = if combat {
                data.profiled_weapon_stats(item)
            } else {
                data.weapon_stats(item)
            };
            fields["weapon"] = serde_json::to_value(weapon)?;
            let split = data.split_armor(item).filter(|_| combat);
            let stats = if combat {
                data.combat_armor_stats(item)
                    .or_else(|| split.map(|s| s.stats))
            } else {
                data.armor_stats(item)
            };
            if let Some(armor) = stats {
                fields["armor"] = armor_report(armor, None);
                let profile = data
                    .armor_profile(item)
                    .or_else(|| split.map(|s| s.profile));
                if let Some(profile) = profile.filter(|_| combat) {
                    armor_details(&mut fields["armor"], profile, 0);
                }
            }
            if ranged {
                fields["gun"] = serde_json::to_value(data.gun_stats(item))?;
                if let Some(stats) = data.gun_stats(item) {
                    fields["gun"]["modes"] = serde_json::to_value(&stats.modes)?;
                    fields["gun"]["reliability"] = serde_json::to_value(stats.reliability)?;
                }
                if let Some(part) = data.gun_mod_stats(item) {
                    fields["gun_mod"] = serde_json::to_value(part)?;
                    if let Some(wear) = part.wear {
                        fields["gun_mod"]["supported"] = true.into();
                        fields["gun_mod"]["wear"] = serde_json::to_value(wear)?;
                    }
                    if part.waterproof {
                        fields["gun_mod"]["supported"] = true.into();
                        fields["gun_mod"]["waterproof"] = true.into();
                    }
                    if part.adds_firing_modes() {
                        fields["gun_mod"]["supported"] = true.into();
                        fields["gun_mod"]["modes"] = serde_json::to_value(&part.modes)?;
                    }
                    if part.needs_installation_roll(true) {
                        fields["gun_mod"]["difficult"] = true.into();
                        fields["gun_mod"]["supported"] = true.into();
                    }
                }
                fields["ammo"] = serde_json::to_value(data.ammo_stats(item))?;
                if let Some(ammo) = data.ammo_stats(item) {
                    fields["ammo"]["loudness"] = ammo.loudness.into();
                }
                fields["magazine"] = serde_json::to_value(data.magazine_stats(item))?;
                fields["explosion"] = serde_json::to_value(data.explosion_stats(item))?;
                if let Some(pulse) = data.pulse_tool(item) {
                    fields["pulse"] = serde_json::to_value(pulse)?;
                }
                if let Some(thrown) = data.thrown_tool(item) {
                    fields["thrown"] = serde_json::to_value(thrown)?;
                }
                if let Some(payload) = data.payload_tool(item) {
                    fields["payload"] = serde_json::to_value(payload)?;
                }
                fields["throw_damage"] = serde_json::to_value(data.throw_damage(item, 8))?;
                fields["throw_range"] =
                    serde_json::to_value(data.definition_for_item(item).map(|d| d.throw_range(8)))?;
            }
            if combat {
                if let Some(def) = data.definition_for_item(item) {
                    fields["conductive"] = def.conductive.into();
                    let shield = data.blocking_armor(item);
                    let bonus = def.block_bonus(shield.is_some());
                    if bonus > 0 && (weapon.is_some() || shield.is_some()) {
                        let chance =
                            |part| shield.map_or(0, |(a, _)| a.intercept_chance(bonus, part, None));
                        fields["campaign_block"] = serde_json::json!({
                            "bonus": bonus,
                            "worn": shield.is_some(),
                            "projectile_torso": chance(crt_core::BodyPart::Torso),
                            "projectile_leg": chance(crt_core::BodyPart::LegL),
                        });
                        if let Some((armor, profile)) = shield {
                            fields["armor"] = armor_report(armor, None);
                            armor_details(&mut fields["armor"], profile, 0);
                        }
                    }
                    if weapon.is_some() {
                        fields["durability"] =
                            serde_json::to_value(data.profiled_durability(item))?;
                        let (edge, damage) = if let Some(a) = def.preview_melee_attack() {
                            fields["weapon"]["attacks"] = serde_json::to_value(&def.melee_attacks)?;
                            (a.edge(), a.amount(a.edge(), 0))
                        } else {
                            (def.edge_type(), def.cutting_at_level(0))
                        };
                        fields["weapon"]["edge"] = serde_json::to_value(edge)?;
                        fields["weapon"]["edge_damage"] = damage.into();
                    }
                }
            }
            println!("{}", serde_json::to_string_pretty(&fields)?);
        }
        Command::ListSites => {
            use crt_core::overmap::Building;
            let (data, maps) = load_start_maps()?;
            let sites = data.site_catalog()?;
            print_ids(
                sites.ids().filter(|id| {
                    Building::new(&sites, &data, &maps, id, seed.unwrap_or(42)).is_ok()
                }),
            )?;
        }
        Command::ListMaps => {
            ensure!(seed.is_none(), "--list-maps does not take a seed");
            let (data, maps) = load_maps()?;
            if expanded {
                let ids = maps
                    .ids()
                    .chain(maps.additional_ids(&data))
                    .collect::<std::collections::BTreeSet<_>>();
                print_ids(ids.into_iter())?;
            } else {
                print_ids(maps.ids())?;
            }
        }
        Command::Mapgen(id) => {
            let seed = seed.unwrap_or(0);
            let (catalog, maps) = load_maps()?;
            let generated = maps
                .build_populated(&catalog, &id, seed)
                .context("could not generate map. Use --list-maps for supported ids")?;
            println!("{}", view::preview(&generated, &id, seed, language, spawns));
        }
        Command::CheckData => {
            let (data, maps) = load_maps()?;
            maps.validate(&data).context(DATA_HINT)?;
            let checked = maps.record_count();
            let mission = start(&data).build(&data, Some(&maps))?;
            let map = mission.world.map();
            let label = if seed.is_some() { "valley" } else { "relay" };
            let mut suffix = seed.map(|n| format!(" seed={n}")).unwrap_or_default();
            suffix.push_str(&format!(
                " additional_maps={} additional_ids={}",
                maps.additional_record_count(&data),
                maps.additional_ids(&data).len()
            ));
            if let Some(id) = mission.sector_id() {
                suffix.push_str(&format!(" sector={id}"));
            }
            if survival {
                suffix.push_str(&format!(
                    " survival=true zombies={}",
                    mission.world.zombies().len()
                ));
                if combat {
                    let kinds = || data.item_ids().filter_map(|id| data.item_kind(id));
                    let weapons = kinds()
                        .filter(|&k| {
                            if mission.world.weapon_attacks_enabled() {
                                data.profiled_weapon_stats(k).is_some()
                            } else {
                                data.combat_weapon_stats(k).is_some()
                            }
                        })
                        .count();
                    let armor = kinds()
                        .filter(|&k| data.combat_armor_stats(k).is_some())
                        .count();
                    suffix.push_str(&format!(
                        " combat=true combat_weapons={weapons} combat_armor={armor}"
                    ));
                }
                if ranged {
                    let kinds = || data.item_ids().filter_map(|id| data.item_kind(id));
                    let guns = kinds().filter(|&k| data.gun_stats(k).is_some()).count();
                    let ammunition = kinds().filter(|&k| data.ammo_stats(k).is_some()).count();
                    let magazines = kinds()
                        .filter(|&k| data.magazine_stats(k).is_some())
                        .count();
                    let explosives = kinds()
                        .filter(|&k| data.explosion_stats(k).is_some())
                        .count();
                    suffix.push_str(&format!(" ranged=true guns={guns} ammunition={ammunition} magazines={magazines} explosives={explosives}"));
                }
                if let Some(injuries) = mission.world.injuries() {
                    suffix.push_str(" injuries=true");
                    for (part, state) in injuries.parts() {
                        suffix.push_str(&format!(" {}_max_hp={}", part.id(), state.max_hp));
                    }
                }
                let rules = data.stamina_rules();
                suffix.push_str(&format!(
                    " stamina_max={} stamina_regen={} walk_burn={} min_move_cost={}",
                    rules.maximum, rules.regen, rules.walk_burn, rules.min_move_cost
                ));
                for (item, name) in [
                    (Item::Bat, "bat"),
                    (Item::Cudgel, "cudgel"),
                    (Item::Flail, "flail"),
                ] {
                    let weapon = data
                        .weapon_stats(item)
                        .with_context(|| format!("missing {}", data.item_id(item)))?;
                    suffix.push_str(&format!(
                        " {name}_damage={} {name}_attack_cost={} {name}_reach={} {name}_weight_mg={}",
                        weapon.bashing, weapon.attack_cost, weapon.reach, weapon.weight_mg
                    ));
                }
                for (item, name) in [(Item::Jacket, "jacket"), (Item::Kevlar, "kevlar")] {
                    let armor = data
                        .armor_stats(item)
                        .with_context(|| format!("missing {}", data.item_id(item)))?;
                    suffix.push_str(&format!(
                        " {name}_protection={} {name}_coverage={} {name}_encumbrance={}",
                        armor.protection, armor.coverage, armor.encumbrance
                    ));
                }
            }
            println!(
                "{NAME} | terrain={} furniture={} {label}={}x{} palettes={} row_maps={checked} regional_templates={} item_groups={} items={} monsters={}{suffix}",
                data.terrains().len(),
                data.furnishings().len(),
                map.width(),
                map.height(),
                data.palette_names().len(),
                data.regional_template_count(),
                data.item_group_count(),
                data.item_count(),
                data.monster_definitions().len()
            );
        }
        Command::Route => {
            let (data, maps) = if sector.is_some() {
                let (data, maps) = load_maps()?;
                (data, Some(maps))
            } else {
                (load()?, None)
            };
            let options = start(&data);
            let profile = options.survivor;
            let session = Session::new(options.build(&data, maps.as_ref())?);
            if let Some(id) = &sector {
                eprintln!("sector={id}");
            }
            if let Some(seed) = seed {
                match profile {
                    Some(p) if custom_stats => eprintln!(
                        "seed={seed} survival=true strength={} dexterity={} melee={} stamina={}",
                        p.strength, p.dexterity, p.melee, p.stamina
                    ),
                    Some(_) => eprintln!("seed={seed} survival=true"),
                    None => eprintln!("seed={seed}"),
                }
            }
            if ranged {
                eprintln!("ranged=true");
                if let Some(id) = &ranged_kit {
                    eprintln!("ranged_kit={id}");
                }
            }
            if combat {
                eprintln!("combat=true");
            }
            if let Some(options) = injury_start {
                eprintln!("injuries=true");
                if let Some(w) = options.wound {
                    eprintln!(
                        "wound={}:{}:{}",
                        w.part.id(),
                        serde_json::to_value(w.kind)?.as_str().expect("injury kind"),
                        w.damage
                    );
                }
            }
            if let Some(id) = shelter_item {
                eprintln!("shelter_item={id}");
            }
            match kit {
                ShelterKit::Water => eprintln!("water_kit=true"),
                ShelterKit::Armor => eprintln!("armor_kit=true"),
                ShelterKit::Standard => {}
            }
            match weapon_wear {
                WeaponWear::Always => eprintln!("weapon_wear=always"),
                WeaponWear::Off | WeaponWear::Legacy => eprintln!("weapon_wear=off"),
                WeaponWear::Normal => {}
            }
            if manual {
                eprintln!("manual_pickup=true dangerous_pickups={dangerous}");
            }
            println!("{}", winning_route(&session)?);
        }
        Command::Replay(_) | Command::Play | Command::Demo | Command::Overmap => {
            // Ask before loading. A terminal that is lost on the way must not
            // turn play into a printed frame.
            let at_terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
            let manual_path = save_path
                .as_deref()
                .or(load_path.as_deref())
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| Path::new("crt-save.json").into());
            let manual_path = manual_path.as_ref();
            let mods_dir = plan
                .as_ref()
                .map(|_| compatibility.directory(&data_dir))
                .transpose()?;
            for path in std::iter::once(manual_path).chain(autosave_path.as_deref()) {
                if compatibility.world {
                    let input = compatibility
                        .import
                        .as_ref()
                        .context("missing BN world path")?
                        .canonicalize()?;
                    let folder = input.parent().context("missing BN directory")?;
                    let parent = path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(Path::new("."))
                        .canonicalize()?;
                    ensure!(
                        !parent.starts_with(folder),
                        "choose save paths outside the BN world directory"
                    );
                }
                checkpoint::protect_inputs(
                    path,
                    compatibility.import.as_deref(),
                    mods_dir.as_deref(),
                )?;
            }
            if web_addr.is_some() {
                web::protect_slots(
                    manual_path,
                    compatibility.import.as_deref(),
                    mods_dir.as_deref(),
                )?;
            }
            #[cfg(feature = "graphics")]
            if graphics {
                graphics::protect_slots(
                    manual_path,
                    compatibility.import.as_deref(),
                    mods_dir.as_deref(),
                )?;
            }
            let approved = compatibility.lua.as_deref().unwrap_or_default();
            let create_in_browser = web_addr.is_some()
                && !survival
                && saved.is_none()
                && compatibility.import.is_none();
            let (data, maps) = if create_in_browser
                || campaign
                || sector.is_some()
                || encounter.is_some()
                || saved
                    .as_ref()
                    .is_some_and(|s| s.campaign || s.encounter.is_some() || s.sector.is_some())
            {
                // Map extras of a campaign's regions draw with the start maps.
                let (catalog, maps) = if create_in_browser
                    || campaign
                    || saved.as_ref().is_some_and(|s| s.campaign)
                    || site.is_some()
                    || quest_giver.is_some()
                    || quest_id.is_some()
                    || character.is_some()
                    || saved.as_ref().is_some_and(|s| {
                        s.character.is_some()
                            || s.site.is_some()
                            || s.quest_giver.is_some()
                            || s.quest_id.is_some()
                    }) {
                    load_start_maps()?
                } else {
                    load_maps()?
                };
                (catalog, Some(maps))
            } else {
                (load()?, None)
            };
            // They live until the process ends, so nobody has to take them apart.
            let mut data = ManuallyDrop::new(data);
            let maps = maps.map(ManuallyDrop::new);
            let maps = maps.as_deref();
            compatibility.add_artifacts(&mut data, saved.as_ref())?;
            if create_in_browser {
                data.enable_implant_rules();
                if saved.is_none() && !powers.magical_nights {
                    mission::PowerOptions::prepare_mod_magic(&mut data, plan.as_ref())?;
                }
            }
            saved.as_ref().map_or(powers, |s| s.powers).load(
                &mut data,
                &data_dir,
                plan.as_ref().and_then(|p| p.root("MagicalNights")),
            )?;
            if saved.as_ref().map_or(true, |game| {
                game.campaign_rules
                    .is_some_and(|r| r >= mission::CampaignRules::SpellTraining)
            }) {
                saved.as_ref().map_or(powers, |s| s.powers).load_teachers(
                    &mut data,
                    &data_dir,
                    plan.as_ref().and_then(|p| p.root("MagicalNights")),
                )?;
            }
            mod_notice::print(&data, approved, language);
            // The options of the world lie over the data that is loaded now.
            let world = match &saved {
                Some(saved) => saved.world_catalog(&data)?,
                None if new_world.is_default() => None,
                None => Some(data.for_world(&new_world)?),
            };
            let data = world.map_or(data, ManuallyDrop::new);
            let interactive =
                graphics || web_addr.is_some() || (matches!(command, Command::Play) && at_terminal);
            let mut web_server = web_addr
                .map(|addr| {
                    web::Server::bind(
                        addr,
                        web::WebConfig {
                            roots: web::StaticRoots::from_data_dir(&data_dir),
                            allowed_hosts: web::AllowedHosts::from_env(),
                            languages: Languages::new(&data_dir, plan.as_ref()),
                            locale,
                            save_on_exit: save_path.is_some(),
                        },
                    )
                })
                .transpose()?;
            let slot = checkpoint::Slot {
                path: manual_path,
                data_dir: &data_dir,
                data: &data,
            };
            let check_web_paths =
                web_server.is_some() && (save_path.is_some() || create_in_browser);
            let prepare = |session, load| -> Result<_> {
                let mut autosave =
                    checkpoint::Autosave::new(&slot, autosave_path.as_deref(), load, &session)?;
                if save_path.is_some() {
                    slot.check()
                        .with_context(|| format!("checking save path {}", slot.path.display()))?;
                }
                if check_web_paths {
                    web::check_web_saves(&client::slots::Storage {
                        manual: &slot,
                        autosave: &mut autosave,
                        maps,
                        load,
                    })?;
                }
                // A server can be stopped before the first player connects.
                // Save just the automatic checkpoint when both paths are set.
                if create_in_browser && load.is_none() {
                    if autosave_path.is_some() {
                        // An identical draft and seed can reproduce the old
                        // autosave byte for byte. It must still win over the
                        // previous survivor's manual save after a restart.
                        autosave.save_for_resume(&session, save_path.as_deref())?;
                    } else if save_path.is_some() {
                        autosave.save_slot(&slot, &session)?;
                    }
                }
                Ok((session, autosave, load))
            };
            let restore = |saved: checkpoint::Checkpoint, path| {
                let course = maps.filter(|_| saved.course.is_some());
                let game = match course {
                    Some(maps) => client::tutorial::resume(saved, &data, maps)
                        .and_then(|game| game.context("no progress of the tutorial")),
                    None => checkpoint::restore_authorized(saved, &data, maps, approved),
                };
                let game = game.with_context(|| format!("loading {}", Path::display(path)))?;
                prepare(game, Some(path))
            };
            let latest_path = if saved.is_none() && web_server.is_some() && create_in_browser {
                checkpoint::Slot::latest_save(autosave_path.as_deref(), save_path.as_deref())
                    .map(|(path, _)| path)
            } else {
                None
            };
            let (mut session, mut autosave, loaded_from) = match saved {
                Some(saved) => {
                    let path = load_path.as_deref().or(save_path.as_deref());
                    restore(saved, path.expect("save path"))?
                }
                None => {
                    if let Some(hazard) = hazard {
                        hazard::check(hazard, &data)?;
                    }
                    let setup_game = |options: Start<'_>| -> Result<Session<'_>> {
                        let mut imported = compatibility.read_import(&data)?;
                        let is_import = imported.is_some();
                        let mut game = Start {
                            bn_import: imported.as_ref(),
                            ..options
                        }
                        .prepare(&data, maps)?;
                        if let Some(save) = &mut imported {
                            save.send_upstairs(&mut game.world, maps);
                        }
                        // BN reports the fault data that it cannot use.
                        if let Some(recipes) = game.recipes() {
                            for (id, why) in &recipes.fault_errors {
                                eprintln!("fault {id}: {why}");
                            }
                        }
                        if let Some(save) = &imported {
                            for warning in save.warnings() {
                                let source = language.text("BN 가져오기", "BN import");
                                eprintln!(
                                    "{source}: {}",
                                    compat::import_warning(warning, language)
                                );
                            }
                        }
                        let setup = compatibility.setup(&data, plan.as_ref(), imported)?;
                        compat::activate_with_maps(&mut game, &data, setup, approved, maps)?;
                        game.activate_start()?;
                        #[cfg(feature = "lua")]
                        if let Some(maps) = maps {
                            for line in maps.take_mapgen_notices() {
                                game.world.add_lua_notice(line);
                            }
                        }
                        if interactive
                            && options.campaign
                            && !manual
                            && !dangerous
                            && !is_import
                            && game.world.in_wave(crt_core::gates::UI_PICKUP_RULES)
                        {
                            game.world.set_pickup_limit_capacity(true)?;
                        }
                        let mut session = Session::new(game);
                        session.set_export_language(language);
                        Ok(session)
                    };
                    if let Some(server) = web_server.as_mut().filter(|_| create_in_browser) {
                        let resume = latest_path
                            .as_deref()
                            .map(|path| move || restore(checkpoint::load(path)?, path));
                        let Some(ready) = server.create(
                            &data,
                            seed,
                            // The browser starts with BN's manual pickup default.
                            // Preserve an explicit command-line carry policy.
                            |options| {
                                setup_game(if manual {
                                    Start { pickup, ..options }
                                } else {
                                    options
                                })
                            },
                            |game| prepare(game, None),
                            resume,
                        )?
                        else {
                            return Ok(());
                        };
                        ready
                    } else if tutorial {
                        let maps = maps.context("the tutorial needs the maps of BN")?;
                        prepare(client::tutorial::first(&data, maps)?, None)?
                    } else {
                        prepare(setup_game(start(&data))?, None)?
                    }
                }
            };
            #[cfg(feature = "lua")]
            mod_notice::print_hooks(&session.mission.world.lua_waiting_hooks(), language);
            // A game that ends with an error of the terminal is saved first.
            let mut ended = Ok(terminal::End::Quit);
            if interactive {
                let mut storage = client::slots::Storage {
                    manual: &slot,
                    autosave: &mut autosave,
                    maps,
                    load: loaded_from,
                };
                session.set_export_dir(
                    save_path
                        .as_deref()
                        .or(autosave_path.as_deref())
                        .or(load_path.as_deref())
                        .and_then(|p| p.parent())
                        .filter(|p| !p.as_os_str().is_empty()),
                );
                if let Some(server) = web_server {
                    // The web loop owns the active slot and reports any final write error.
                    // The generic exit handler below would always write the primary path.
                    return server.serve(&mut session, &mut storage);
                }
                let mut languages = Languages::new(&data_dir, plan.as_ref());
                languages.enable_names_of(&session.mission);
                if graphics {
                    #[cfg(feature = "graphics")]
                    graphics::play(&mut session, languages, locale, &mut storage)?;
                } else {
                    let color = env::var_os("NO_COLOR").is_none();
                    let language = open_language(&mut languages, locale);
                    session.set_export_language(language);
                    let view = View { language, color };
                    ended = terminal::play(&mut session, view, languages, &mut storage);
                }
            } else if let Command::Replay(keys) = &command {
                session.replay(keys)?;
            } else if matches!(command, Command::Overmap) {
                session.mode = Mode::Overmap;
            } else if matches!(command, Command::Demo) {
                session.replay(&winning_route(&session)?)?;
                ensure!(
                    session.mission.phase == Phase::Transmitted,
                    "demo did not reach the relay"
                );
            }
            if (interactive || !matches!(command, Command::Play))
                && (!interactive || session.mission.phase != Phase::Dead)
            {
                autosave.flush()?;
                if save_path.is_some()
                    && (!interactive
                        || autosave.active_slot().is_some()
                        || !autosave.loaded_from_auto(loaded_from)?)
                {
                    let active = autosave.active_slot().unwrap_or(slot.path);
                    autosave.save_exit_slot(&slot, active, loaded_from, &session)?;
                }
                autosave.save(&session)?;
            }
            if ended? == terminal::End::Tutorial {
                return run_tutorial(&data_dir, locale, manual_path);
            }
            if let Some(course) = &session.course {
                if course.wish == Some(mission::tutorial::Wish::Create) {
                    println!("{}", mission::tutorial::first_campaign(language));
                }
            }
            if matches!(command, Command::Replay(_)) {
                let mut state = report(&session.mission);
                if session.menu.deploying {
                    let id = session.menu.id.context("missing deployment item")?;
                    let plan = session
                        .mission
                        .world
                        .robot_deployment(id)
                        .context("missing deployment plan")?;
                    state["robot_deployment"] = serde_json::json!({"id":id, "plan":plan});
                }
                #[cfg(feature = "lua")]
                if let Some((_, q, yes)) = session
                    .menu
                    .pending_callback(&session.mission.world, session.mode)
                {
                    state["lua_item_prompt"] = serde_json::json!({"question":q,"yes_allows":yes});
                }
                if session.mission.campaign.is_some() {
                    if let Some((dir, _)) = &session.stair_push {
                        state["stairs"]["confirm"] = match dir {
                            crt_core::overmap::Vertical::Up => "up",
                            crt_core::overmap::Vertical::Down => "down",
                        }
                        .into();
                    } else if let Some((dir, to)) = &session.stair_one_way {
                        state["stairs"]["one_way_confirm"] = serde_json::json!({
                            "direction": match dir {
                                crt_core::overmap::Vertical::Up => "up",
                                crt_core::overmap::Vertical::Down => "down",
                            },
                            "to": to,
                        });
                    }
                    state["guide_exit"] = serde_json::to_value(session.guide_exit)?;
                    if let Some(stair) = session.guide_stair {
                        state["guide_stair"] = serde_json::to_value(stair)?;
                    }
                    if session.mode == Mode::Weather {
                        state["forecast"] = serde_json::json!(session.mission.forecast());
                    }
                    if session.mode == Mode::Vehicle {
                        state["vehicle"] = session.vehicle_info();
                    }
                    if session.mode == Mode::Community {
                        state["community"] = session.community_info();
                        if let Some(direction) = session.community.cat_direction {
                            if let Some(target) = cat_target(&session.mission, Some(direction)) {
                                state["field_target"] = target;
                            }
                        }
                    }
                    if session.mode == Mode::Powers {
                        state["powers_menu"] = session.powers.info(&session.mission.world);
                    }
                    if session.mode == Mode::Tactics {
                        state["tactics_menu"] = serde_json::to_value(session.tactics)?;
                    }
                    if session.mode == Mode::Mobility {
                        state["mobility"] = serde_json::to_value(&session.mobility)?;
                        let world = &session.mission.world;
                        if let Some(dir) = session
                            .mobility
                            .direction
                            .filter(|_| world.native_pet_orders_enabled())
                        {
                            if let Some(stock) = world.livestock(dir) {
                                state["mobility"]["livestock"] = serde_json::to_value(stock)?;
                            }
                            if let Some(card) = world.robot_card(dir) {
                                state["mobility"]["robot_card"] = serde_json::to_value(card)?;
                            }
                            if let Some(pay) = world.bot_payment(dir) {
                                state["mobility"]["bot_payment"] = serde_json::to_value(pay)?;
                            }
                            if let Some(off) = world.robot_shutdown(dir) {
                                state["mobility"]["robot_shutdown"] = serde_json::to_value(off)?;
                            }
                            if let Some(reload) = world.robot_reload(dir) {
                                state["mobility"]["robot_reload"] = serde_json::to_value(reload)?;
                            }
                            if let Some(mech) = session.mobility.selected_mech(world) {
                                state["mobility"]["mech"] = serde_json::to_value(mech)?;
                                state["mobility"]["battery_actions"] =
                                    serde_json::to_value(world.mech_actions(dir))?;
                            }
                            if world.native_pet_push_enabled() {
                                state["mobility"]["can_push"] =
                                    session.mobility.can_push(world).into();
                            }
                            if world.native_pet_training_enabled() {
                                state["mobility"]["training_preview"] =
                                    serde_json::to_value(world.pet_training_preview(dir))?;
                            }
                            if world.native_pet_play_enabled() {
                                state["mobility"]["play_preview"] =
                                    serde_json::to_value(world.pet_play_preview(dir))?;
                            }
                            if world.native_pet_feeding_enabled() {
                                state["mobility"]["feeding"] =
                                    serde_json::to_value(world.pet_feeding(dir))?;
                            }
                            if world.native_pet_armor_enabled() {
                                state["mobility"]["armor_actions"] =
                                    serde_json::to_value(world.pet_armor_actions(dir))?;
                            }
                            if world.native_pet_bags_enabled() {
                                state["mobility"]["bag_actions"] =
                                    serde_json::to_value(world.pet_bag_actions(dir))?;
                            }
                            if world.native_pet_stash_enabled() && session.mobility.bag.is_some() {
                                state["mobility"]["stash_items"] =
                                    serde_json::to_value(world.pet_stash_items(dir))?;
                                if let Some(stash) = &session.mobility.stash {
                                    state["mobility"]["stash_preview"] = serde_json::to_value(
                                        world.pet_stash_preview(dir, &stash.selected)?,
                                    )?;
                                }
                            }
                            if world.can_rename_pet(dir) {
                                state["mobility"]["can_rename"] = true.into();
                                state["mobility"]["can_order"] = world.can_order_pet(dir).into();
                            }
                        }
                        if let Some(choices) =
                            session.mobility.leash_choices(&session.mission.world)
                        {
                            state["mobility"]["leash_actions"] =
                                serde_json::to_value(choices.actions)?;
                            state["mobility"]["ropes"] = serde_json::to_value(choices.ropes)?;
                        }
                    }
                    if session.mode == Mode::Homestead {
                        state["homestead"] = session.homestead_info();
                    }
                    if session.mode == Mode::Crafting {
                        let rows = session.crafting.rows(&session.mission);
                        state["crafting"] = serde_json::to_value(&session.crafting)?;
                        state["crafting"]["matches"] = serde_json::json!(rows.len());
                        state["crafting"]["recipe"] =
                            serde_json::json!(rows.get(session.crafting.index).map(|r| &r.id));
                        let mission = &session.mission;
                        if mission.world.recipe_learning() {
                            let guide = rows
                                .get(session.crafting.index)
                                .filter(|r| !mission.knows_recipe(&r.id))
                                .zip(mission.recipes())
                                .and_then(|(r, all)| mission.world.recipe_guide(all, &r.id));
                            state["crafting"]["book"] = serde_json::to_value(guide)?;
                        }
                    }
                    if session.mode == Mode::Character {
                        state["character_page"] = (session.character_page + 1).into();
                        state["character_offset"] = session.character_offset.into();
                        #[cfg(feature = "lua")]
                        if let Some(id) = session.lua_skill_selection() {
                            state["lua_skill"] =
                                serde_json::to_value(session.mission.world.lua_skill_info(id)?)?;
                        }
                    }
                    if session.mode == Mode::Rest {
                        state["waiting"] = true.into();
                        if session.sleeping {
                            state["sleeping"] = true.into();
                        }
                    }
                }
                if let Some(menu) = session.panel() {
                    state["panel"] = serde_json::to_value(menu)?;
                }
                if let Some(aim) = session.aim {
                    state["aim"] = serde_json::to_value(aim)?;
                }
                if session.mode == Mode::Treat {
                    state["treatment_pending"] = true.into();
                }
                if session.mode == Mode::Combat {
                    state["combat_page"] = (session.combat_page + 1).into();
                    state["combat_pages"] = session.combat_pages().into();
                }
                println!("{state}");
            } else if !interactive {
                let mut languages = Languages::new(&data_dir, plan.as_ref());
                languages.enable_names_of(&session.mission);
                let view = View {
                    language: open_language(&mut languages, locale),
                    color: false,
                };
                println!("{}", view.frame(&session, 80, 24));
            }
        }
    }
    Ok(())
}

/// A playable starting wound may still be too severe for the automatic route.
fn winning_route(session: &Session) -> Result<String> {
    let route = session.solution();
    ensure!(
        !route.is_empty(),
        "no surviving automatic route for this start. Try playing manually"
    );
    Ok(route)
}

fn type_values(value: impl Fn(DamageType) -> u32) -> serde_json::Value {
    DamageType::ALL
        .into_iter()
        .map(|kind| (kind.id().to_owned(), serde_json::Value::from(value(kind))))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn armor_details(fields: &mut serde_json::Value, profile: crt_core::ArmorProfile, damage: u32) {
    fields["layer"] = serde_json::json!(profile.layer);
    fields["damage"] = damage.into();
    fields["max_damage"] = profile.max_damage.into();
    fields["damage_level"] = profile.damage_level(damage).into();
    fields["resistance"] = type_values(|kind| u32::from(profile.resistance(kind, damage)));
}

/// List the actual side of a worn shield. Before a side is chosen, use the
/// original either-side tokens instead of implying that both arms are covered.
fn armor_report(stats: ArmorStats, side: Option<Side>) -> serde_json::Value {
    let mut covers = Vec::new();
    let slot = if stats.is_shield() {
        "shield"
    } else if stats.is_gloves() {
        "gloves"
    } else if stats.covers(BodyPart::Torso) {
        "torso"
    } else {
        "clothing"
    };
    if stats.is_shield() && side.is_none() {
        covers.push("arm_either");
        if stats.covers_hand(Side::Left, None) {
            covers.push("hand_either");
        }
    } else {
        covers.extend(
            BodyPart::ALL
                .into_iter()
                .filter(|&part| stats.covers_on(part, side))
                .map(BodyPart::id),
        );
        for (hand, id) in [(Side::Left, "hand_l"), (Side::Right, "hand_r")] {
            if stats.covers_hand(hand, side) {
                covers.push(id);
            }
        }
        for (foot, id) in [(Side::Left, "foot_l"), (Side::Right, "foot_r")] {
            if stats.covers_foot(foot) {
                covers.push(id);
            }
        }
        let mut parts = stats.portion_groups().into_iter().flat_map(|g| g.0);
        if parts.any(|p| p == crt_core::CoverPart::Mouth) {
            covers.push("mouth");
        }
    }
    let mut report = serde_json::json!({
        "slot":slot, "covers":covers, "protection":stats.protection,
        "coverage":stats.coverage, "encumbrance":stats.encumbrance,
    });
    if stats.is_split() {
        report["portions"] = stats
            .portion_groups()
            .into_iter()
            .map(|(parts, coverage, encumbrance)| {
                let covers: Vec<_> = parts.into_iter().map(crt_core::CoverPart::id).collect();
                serde_json::json!({
                    "covers":covers, "coverage":coverage, "encumbrance":encumbrance,
                })
            })
            .collect();
    }
    report
}

fn gun_report(
    world: &crt_core::World,
    id: u64,
    gun: crt_core::RangedWeaponState,
) -> serde_json::Value {
    let mut value = serde_json::json!({
        "weapon":world.item_id(gun.weapon), "magazine":gun.magazine.map(|i|world.item_id(i)),
        "magazine_instance":gun.magazine_id, "ammo":gun.ammo.map(|i|world.item_id(i)),
        "rounds":gun.rounds, "capacity":gun.capacity,"range":gun.range,
    });
    if id == 0 {
        value["integrated"] = true.into();
        value["mode"] = world.mech_fire_mode().into();
        value["battery_charges"] = world.mech_charge().into();
        return value;
    }
    if world.gun_mods_enabled() {
        value["gun_mods"] = world.gun_mods(id).map(|(part, kind)| {
            let mut row = serde_json::json!({
                "instance":part,"item":world.item_id(kind),"location":world.map().catalog().gun_mod_stats(kind).map(|m|&m.location)
            });
            if let Some((damage, limit)) = world.gun_mod_damage(part) {
                row["damage"] = damage.into();
                row["max_damage"] = limit.into();
            }
            row
        }).collect();
        if world.advanced_gun_mods_enabled() {
            value["damage_level"] = world.weapon_condition(id).map(|w| w.level).into();
            if world.bipod_fitted(id) {
                value["bipod_braced"] =
                    (world.weapon_instance() == Some(id) && world.gun_support_available()).into();
            }
        }
        if world.dusty(id) {
            value["dusty"] = true.into();
        }
        if let Some(stats) = world.fitted_gun_stats(id) {
            if let Some(state) = world.gun_condition(id) {
                value["condition"] = serde_json::json!(state);
                value["reliability"] = serde_json::json!(stats.reliability);
                if world.gun_upkeep() {
                    value["accurized"] = world.gun_accurized(id).into();
                    value["repair"] = match world.gun_repair_preview(id) {
                        Ok(plan) => serde_json::json!({
                            "kit": plan.kit, "charges": plan.charges, "moves": plan.moves,
                            "before": plan.before, "after": plan.after,
                        }),
                        Err(denial) => serde_json::json!({"denied": denial.to_string()}),
                    };
                }
                if world.gun_maintenance_enabled() {
                    value["maintenance"] = world.gun_maintenance_options(id).into_iter().map(|(method, service)| {
                        let remaining = world.work_remaining(id, crt_core::crafting::ItemWork::Maintain(method.clone()));
                        serde_json::json!({
                            "method": method, "moves": service.moves, "remaining": remaining,
                            "skills": service.skills, "ready": world.gun_maintenance_preview(id,method.clone()).is_ok()
                        })
                    }).collect();
                }
            }
            let barrels = world.auxiliary_guns(id);
            if !barrels.is_empty() {
                let selected = world.selected_auxiliary(id).map(|aux| aux.mod_id);
                value["auxiliary"] = barrels
                    .into_iter()
                    .map(|aux| {
                        serde_json::json!({
                            "item": world.item_id(aux.kind), "instance": aux.mod_id,
                            "ammo": aux.ammo.map(|i| world.item_id(i)), "rounds": aux.rounds,
                            "capacity": aux.capacity, "selected": selected == Some(aux.mod_id),
                        })
                    })
                    .collect();
            }
            if let Some(mode) = world.fire_mode(id).filter(|m| stats.modes.contains_key(*m)) {
                value["mode"] = mode.into();
                value["modes"] = serde_json::json!(stats.modes);
                let count = stats.modes[mode];
                value["shots_ready"] = if stats.reload_and_shoot {
                    u16::from(gun.ammo.is_some())
                } else {
                    count.min(gun.rounds / stats.ammo_to_fire)
                }
                .into();
            }
            value["sight_dispersion"] = stats.sight_dispersion.into();
        }
        if let Some(shot) = world.loaded_shot(id) {
            value["shot"] = serde_json::json!({"dispersion":shot.dispersion,"recoil":shot.recoil,"damage":shot.damage,"speed":shot.speed});
        }
    }
    value
}

fn cat_target(game: &Mission, direction: Option<crt_core::Direction>) -> Option<serde_json::Value> {
    use serde_json::json;
    let (uid, at, release) = game.cat_action_in(direction)?;
    let action = if release { "release" } else { "capture" };
    let mut target = json!({"mission":"MISSION_ISHERWOOD_CLAIRE_3",
        "native_uid":uid,"at":at,"count":1,"action":action});
    if let Some(odds) = game.world.native_cat_chance(direction) {
        target["one_in"] = json!(odds);
    }
    Some(target)
}

fn report(game: &Mission) -> serde_json::Value {
    use serde_json::json;
    let point = game.world.player();
    let sight = game.world.sight_view();
    let mut result = json!({
        "phase": game.phase, "player": [point.x, point.y],
        "elapsed_moves": game.world.elapsed_moves()
    });
    if let Some(setup) = &game.compatibility {
        setup.report(game, &mut result);
    }
    let dormant: Vec<_> = game
        .world
        .dormant_effects()
        .map(|e| {
            json!({"id":e.id, "part":e.part, "intensity":e.intensity,
                "seconds":e.remaining_seconds})
        })
        .collect();
    if !dormant.is_empty() {
        result["dormant_effects"] = dormant.into();
    }
    if game.encounter.is_none() && game.campaign.is_none() {
        result["remaining_moves"] = game.remaining().into();
    }
    if let Some(valley) = &game.valley {
        result["seed"] = valley.region.seed().into();
        if game.campaign.is_none() {
            result["battery"] = json!([game.battery.x, game.battery.y]);
            result["relay"] = json!([game.relay.x, game.relay.y]);
        }
        result["world_size"] = json!([game.world.map().width(), game.world.map().height()]);
    }
    if let Some(chapter) = game.tutorial() {
        result["seed"] = game.seed().into();
        result["tutorial"] = chapter.id.into();
    }
    if game.world.manual_pickup() {
        result["manual_pickup"] = true.into();
        result["dangerous_pickups"] = game.world.dangerous_pickups().into();
        if game.encounter.is_none() && game.campaign.is_none() {
            result["battery"] = json!([game.battery.x, game.battery.y]);
        }
    }
    if game.campaign.is_some() {
        result["campaign"] = true.into();
        if game.world.hordes_enabled() {
            result["hordes"] = json!(game
                .world
                .horde_sightings()
                .into_iter()
                .map(|entry| json!({
                    "region":[entry.region.x,entry.region.y],
                    "source":if entry.large.is_some(){"seen"}else{"rumor"},
                    "large":entry.large,
                }))
                .collect::<Vec<_>>());
        }
        if game.world.traps_enabled() {
            let world = &game.world;
            result["traps"] = json!({
                "known":world.known_traps().count(),
                "visible":world.known_traps().filter(|(p,_)|sight.can_see(*p)).map(|(p,t)|json!({
                    "position":[p.x,p.y],"id":t.id,"dangerous":world.dangerous_trap(p),
                    "difficulty":t.difficulty,"can_disarm":world.can_disarm_trap(p)
                })).collect::<Vec<_>>(),
                "last":world.trap_event(),"alert":world.trap_alert()
            });
        }
        if let Some(weather) = game.world.weather() {
            result["weather"] = json!(weather);
            if let Some(report) = game.world.storm_report() {
                result["storm"] = json!(report);
            }
            if game.world.layered_floors_enabled() {
                result["local_temperature_c"] = json!(game.world.local_temperature_c());
            }
            result["exposure"] = json!(game.world.exposure());
            if let Some(protection) = game.world.environmental_protection() {
                result["environmental_protection"] = json!(protection);
            }
            if let Some(infection) = game.world.fungal_infection() {
                result["fungal_infection"] = json!(infection);
            }
            if game.world.hazard_fields_enabled() {
                result["field_exposure"] = json!(game
                    .world
                    .fields_at(point)
                    .map(|(kind, _)| (kind, game.world.field_exposure(kind)))
                    .collect::<std::collections::BTreeMap<_, _>>());
                result["corrosion"] = json!(crt_core::ThermalPart::ALL
                    .into_iter()
                    .filter_map(|part| {
                        let seconds = game.world.corrosion_seconds(part);
                        (seconds > 0).then_some(json!({"part":part, "seconds":seconds}))
                    })
                    .collect::<Vec<_>>());
            }
            if let Some(level) = game.world.radiation_at(point) {
                result["radiation"] = json!({"ground":level,"items":game.world.item_radiation(),
                    "protection":game.world.radiation_protection(),"reading":game.world.radiation_reading(),
                    "meter_cost":game.world.scan_cost(crt_core::Scan::Ground),
                    "implant_j":game.world.scan_cost(crt_core::Scan::Implant)});
            }
            if let Some(layers) = game.world.thermal_clothing() {
                result["thermal_clothing"] = crt_core::ThermalPart::ALL
                    .into_iter()
                    .zip(layers)
                    .map(|(part, gear)| {
                        json!({
                            "part":part,
                            "warmth":gear.warmth,
                            "waterproof":gear.waterproof,
                            "wind_resist":gear.wind_resist
                        })
                    })
                    .collect();
            }
            result["sheltered"] = json!(game.world.sheltered(point));
            result["fields"] = json!(game
                .world
                .fields_at(point)
                .collect::<std::collections::BTreeMap<_, _>>());
            if game
                .bn_world()
                .is_some_and(crt_core::BnSave::includes_conditions)
            {
                result["field_ages"] = json!(game
                    .world
                    .fields_at(point)
                    .map(|(k, _)| (k, game.world.signed_field_age_at(point, k)))
                    .collect::<std::collections::BTreeMap<_, _>>());
            }
        }
        if game.world.vehicles_enabled() {
            result["vehicles"] = json!(game.world.vehicles().collect::<Vec<_>>());
            let cables = game.world.vehicle_cables_enabled();
            if cables {
                result["vehicle_cables"] = json!(game.world.vehicle_cables());
            }
            if cables || game.world.vehicle_refrigeration_enabled() {
                for (row, v) in result["vehicles"]
                    .as_array_mut()
                    .expect("vehicle list")
                    .iter_mut()
                    .zip(game.world.vehicles())
                {
                    if cables {
                        row["network_charge_j"] = json!(game.world.vehicle_network_charge_j(v.id));
                    }
                    if game.world.vehicle_refrigeration_enabled() {
                        let holds = game.world.cargo_holds(v.id);
                        if !v.cargo.is_empty() || holds.iter().any(|h| h.cooling.is_some()) {
                            row["holds"] = json!(holds);
                        }
                    }
                }
            }
            result["boarded_vehicle"] = json!(game.world.boarded_vehicle().map(|v| v.id));
            if game.world.passenger_only() {
                result["passenger_only"] = json!(true);
            }
            result["passengers"] = json!(game
                .world
                .npcs()
                .filter(|n| game.world.is_vehicle_passenger(n.id))
                .map(|n| n.id)
                .collect::<Vec<_>>());
            result["vehicle_report"] = json!(game.vehicle_report());
            if game.world.vehicle_hazards_enabled() {
                result["wheel_hit"] = json!(game.world.wheel_hit());
                result["wheel_speed_limit"] = json!(game
                    .world
                    .boarded_vehicle()
                    .and_then(|v| game.world.vehicle_speed_limit(v.id)));
            }
        }
        if game.world.community_enabled() {
            if let Some(campaign) = &game.campaign {
                if let Some(id) = &campaign.quest_id {
                    result["quest_id"] = json!(id);
                    result["quest_route"] = json!(campaign
                        .field_route
                        .iter()
                        .map(|(p, b)| json!({"map":b.id,"region":[p.x,p.y]}))
                        .collect::<Vec<_>>());
                    if let Some((name, at, count)) = game.world.field_target() {
                        result["field_target"] = json!({"mission":name,"at":at,"count":count});
                    }
                }
                if let Some(id) = &campaign.quest_giver {
                    result["quest_giver"] = json!(id);
                }
                if let Some(site) = &campaign.quest_site {
                    result["quest_site"] = json!({"map":site.id,"region":[1,0]});
                }
            }
            if let Some((uid, name, at)) = game.world.native_console() {
                result["field_target"] = json!({"mission":name,"native_uid":uid,"at":at,"count":1});
            }
            if let Some(target) = cat_target(game, None) {
                result["field_target"] = target;
            }
            if let Some(report) = game.cat_report() {
                result["cat_report"] = json!(report);
            }
            let files = game.world.native_mission_files();
            if !files.is_empty() {
                result["native_mission_files"] = json!(files
                    .iter()
                    .map(|(uid, id, file)| json!({"mission_uid":uid,"instance":id,"file":file}))
                    .collect::<Vec<_>>());
            }
            result["npcs"] = json!(game.world.npcs().collect::<Vec<_>>());
            let show_adjustments = game
                .campaign
                .as_ref()
                .is_some_and(|campaign| campaign.rules >= mission::CampaignRules::NativeRecords);
            let equipment: Vec<_> = game
                .world
                .npcs()
                .flat_map(|npc| npc.equipment_ids().map(move |id| (npc.id, id)))
                .filter_map(|(npc, id)| {
                    let item = game.world.cargo_item(id)?;
                    let mut row = json!({
                        "npc": npc, "instance": id,
                        "id": game.world.item_id(item.kind), "count": item.count,
                    });
                    if show_adjustments {
                        if let Some(fit) = game.world.stored_garment_adjustments(id) {
                            row["alterations"] = json!(fit);
                        }
                    }
                    Some(row)
                })
                .collect();
            if !equipment.is_empty() {
                result["npc_items"] = json!(equipment);
            }
            result["camps"] = json!(game.world.camps().collect::<Vec<_>>());
            result["reputation"] = json!(game
                .world
                .npcs()
                .map(|npc| &npc.faction)
                .chain(game.world.rewarded_factions())
                .filter_map(|id| Some((id, game.world.reputation(id)?)))
                .collect::<std::collections::BTreeMap<_, _>>());
            result["community_report"] = json!(game.community_report());
            if let Some(variables) = game.world.dialogue_variables() {
                result["mission_variables"] = json!(variables);
            }
            if let Some(hospital) = game.world.hospital_progress() {
                result["hospital_analysis"] = json!(hospital);
            }
            if let Some((console, machine)) = game.world.hospital_console() {
                result["hospital_console"] = json!({"console":console,"machine":machine});
            }
            if let Some(drop) = game.world.supply_drop() {
                result["supply_drop"] = json!(drop);
            }
            if let Some(camp) = game.world.factory_camp() {
                result["factory_camp"] = json!(camp);
            }
            if let Some(status) = game.world.convoy_status() {
                result["mission_convoy"] = json!(status);
            }
            if let Some(ranch) = game.world.ranch() {
                result["ranch_prospectus"] = json!(ranch);
            }
            if let Some(analyzer) = game.world.analyzer() {
                result["mission_analyzer"] = json!(analyzer);
            }
            if game.world.map().blood_stains().next().is_some() {
                result["blood_stains"] = json!(game.world.map().blood_stains().collect::<Vec<_>>());
            }
            if let Some(mission) = game.world.scenario_mission() {
                result["scenario_mission"] = json!(mission);
            }
            if let Some(lessons) = game.world.mission_lessons() {
                result["mission_lessons"] = json!(lessons);
            }
            if let Some(accounts) = game.world.training_accounts() {
                result["training_accounts"] = json!(accounts);
            }
            if let Some(changes) = game.world.mission_opinions() {
                result["mission_opinions"] = json!(changes);
            }
            if let Some(changes) = game.world.volunteer_opinions() {
                result["volunteer_opinions"] = json!(changes);
            }
            if let Some(rewards) = game.world.mission_rewards() {
                result["mission_rewards"] = json!(rewards);
                result["mission_pets"] = json!(game.world.monsters().iter().filter_map(|m|
                    Some(json!({"name": m.pet_name()?, "id": m.kind.id(), "at": m.position, "hp": m.hp}))
                ).collect::<Vec<_>>());
            }
            result["community_recipes"] = json!(game.world.community_recipes().collect::<Vec<_>>());
        }
        if let Some(grid) = game.world.grid() {
            result["grid"] = json!(grid);
            if let Some(info) = game.world.network_info(game.world.player()) {
                result["network"] = info;
            }
            result["homestead_report"] = json!(game.homestead_report());
        }
        if game.recipes().is_some() {
            result["current_craft"] = json!(game.world.current_craft());
            result["craft_report"] = json!(game.craft_report());
            result["work_report"] = json!(game.work_report());
            result["learned_recipes"] = json!(game.learned_recipes());
        }
        result["clock"] = json!(game.clock());
        if let (Some(profile), Some(training)) = (game.character(), game.training()) {
            result["character"] = json!(profile);
            if let Some(site) = game.campaign.as_ref().and_then(|c| c.start_site.as_ref()) {
                result["start_site"] = json!(site.site);
            }
            result["training"] = json!({
                "skills": training.skills, "practice": training.practice,
                "experience": training.experience, "focus": training.focus,
                "effective_focus":game.world.effective_focus(), "morale": training.effective_morale(),
            });
            if game.world.native_pet_play_enabled() {
                result["training"]["pet_play_morale"] = json!(training.pet_play_morale());
            }
            let disabled = training
                .skills
                .keys()
                .filter(|id| !training.is_training(id))
                .collect::<Vec<_>>();
            if !disabled.is_empty() {
                result["training"]["disabled_training"] = json!(disabled);
            }
            if !training.recovery.is_empty() {
                result["training"]["recovery"] = json!(training.recovery);
            }
        }
        if game.world.senses_enabled() {
            let world = &game.world;
            result["senses"] = json!({
                "light_on": world.carries_light(), "lamp_seconds": world.lamp_seconds(),
                "ambient_light": world.ambient_light(), "light": world.light_at(point),
                "sound": world.sound_at(point), "scent": world.scent_at(point),
                "known_tiles": world.known_tiles(),
            });
            if world.is_deaf() {
                result["senses"]["deaf"] = true.into();
            }
            let warmth = world.warmth();
            if !warmth.is_empty() {
                result["senses"]["warmth"] = json!(warmth);
            }
        }
        if let Some(needs) = game.world.needs() {
            let mut visible = json!(needs);
            visible
                .as_object_mut()
                .expect("needs object")
                .remove("rolls");
            if let Some(state) = visible
                .get_mut("infestation")
                .and_then(serde_json::Value::as_object_mut)
            {
                state.remove("rolls");
            }
            if let Some(state) = visible
                .get_mut("effect_symptoms")
                .and_then(serde_json::Value::as_object_mut)
            {
                state.remove("rolls");
                state.insert("perceived_pain".into(), game.world.perceived_pain().into());
            }
            visible["speed_penalty"] = needs.speed_penalty().into();
            if let Some(debt) = game.world.deprivation() {
                visible["sleep_deprived"] = json!({
                    "level": debt.intensity, "strength": debt.strength,
                    "dexterity": debt.dexterity, "perception": debt.perception,
                    "intelligence": debt.intelligence, "speed": debt.speed,
                });
            }
            result["needs"] = visible;
        }
        if let Some(calendar) = game.calendar() {
            let now = game.world.elapsed_moves();
            result["clock"]["partial_moves"] = (now % u64::from(crt_core::MOVES_PER_TURN)).into();
            result["ticks"] = json!({"minutes":calendar.ticks_between(0,now,60), "hours":calendar.ticks_between(0,now,3600), "midnights":calendar.ticks_between(0,now,86400)});
        }
        result["active_zone"] = game.world.active_zone().into();
        result["visited_zones"] = json!(game.world.visited_zones().collect::<Vec<_>>());
        let coord = game.region_coord();
        result["region"] = json!({"x": coord.x, "y": coord.y, "kind": game.region_kind(), "map": game.region_name()});
        if game.levels_enabled() {
            use crt_core::overmap::Vertical;
            let z = game.world.elevation();
            result["region"]["z"] = json!(z);
            if let Some((up, down)) = game.world.map().lab_landings() {
                result["lab"] = json!({"up":up, "down":down});
            }
            if let Some(building) = game.campaign.as_ref().and_then(|c| c.building.as_deref()) {
                result["site"] = json!({"id":building.id,"x":crt_core::overmap::Building::REGION.x,
                    "y":crt_core::overmap::Building::REGION.y, "floors":building.elevations().collect::<Vec<_>>()});
                if game.region_coord() == crt_core::overmap::Building::REGION {
                    result["site"]["sections"] = json!(building
                        .sections(z)
                        .unwrap_or_default()
                        .iter()
                        .map(|s| &s.map)
                        .collect::<Vec<_>>());
                }
            }
            result["stairs"] = json!({"down":game.can_travel_vertical(Vertical::Down),"up":game.can_travel_vertical(Vertical::Up)});
            let riding = game.world.native_mount_stairs_enabled() && game.world.is_riding();
            let mut costs = Vec::new();
            for (name, dir) in [("down", Vertical::Down), ("up", Vertical::Up)] {
                if game.can_travel_vertical(dir) {
                    let bypass = game.world.native_stair_bypass(dir);
                    if riding {
                        costs.push((name, bypass.as_ref().map_or(0, |p| p.moves)));
                    }
                    if let Some(plan) = bypass {
                        result["stairs"]["bypass"][name] = json!(plan);
                    }
                }
                if let Some(plan) = game.stair_push_plan(dir) {
                    result["stairs"]["push"][name] = json!(plan);
                }
                if riding {
                    if let Some(block) = game.world.mount_stair_block(dir) {
                        result["stairs"]["mount_block"][name] = match block {
                            crt_core::MountStairBlock::Stairs => "stairs",
                            crt_core::MountStairBlock::Ladder => "ladder",
                        }
                        .into();
                    }
                }
            }
            if riding {
                if let Some(&(_, cost)) = costs.first() {
                    if costs.iter().all(|&(_, n)| n == cost) {
                        result["stairs"]["mounted_moves"] = cost.into();
                    } else {
                        for (name, amount) in costs {
                            result["stairs"]["mounted_moves_by_direction"][name] = amount.into();
                        }
                    }
                }
            }
            if let Some(n) = game.world.native_stair_animals_staying() {
                result["stairs"]["animals_staying"] = json!(n);
            }
            if game.one_way_ascent() {
                result["stairs"]["one_way"] = true.into();
            }
        }
        if let Some(save) = game.bn_world() {
            let p = game.world.player();
            if let Some([x, y, z]) = game
                .world
                .map()
                .absolute_position(p)
                .or_else(|| save.world_position(p))
            {
                result["bn_import"]["current_position"] = json!([x, y, z]);
                result["region"] = json!({"kind":"bn","x":x.div_euclid(24),"y":y.div_euclid(24),"z":z,"map":save.terrain_on_map(p,game.world.map())});
            }
        }
        // Both scenario and imported areas span multiple overmap tiles.
        // The exit's landing can be several tiles from the current player.
        let native_kind = if game.scenario_world() {
            Some("scenario")
        } else {
            game.bn_world().map(|_| "bn")
        };
        result["exits"] = mission::SIDES.into_iter().filter_map(|dir| {
            let p = game.region_exit(dir)?;
            if let Some(kind) = native_kind {
                let (_, [x, y, z]) = game.world.native_exit(dir)?;
                return Some(json!({
                    "direction": dir, "position": [p.x, p.y],
                    "region": [x.div_euclid(24), y.div_euclid(24)],
                    "landing": [x, y, z], "kind": kind,
                }));
            }
            let next = coord.neighbor(dir)?;
            Some(json!({"direction":dir, "position":[p.x,p.y], "region":[next.x,next.y], "kind":game.neighbor_kind(dir), "road":game.road(dir), "visited":game.world.zone_map(&next.zone_id()).is_some()}))
        }).collect();
        result["unplaced_monsters"] = game.world.unplaced_monsters().into();
    }
    if let Some(id) = game.sector_id() {
        result["sector"] = id.into();
        result["active_zone"] = game.world.active_zone().into();
        result["visited_zones"] = json!(game.world.visited_zones().collect::<Vec<_>>());
        result["gate"] = json!(game.sector_gate().map(|p| [p.x, p.y]));
        result["target"] = json!(game.target().map(|p| [p.x, p.y]));
        if let Some(p) = game.sector_battery {
            result["battery"] = json!([p.x, p.y]);
            result["battery_zone"] = id.into();
        }
        if game.in_sector() {
            result["unplaced_monsters"] = game.world.unplaced_monsters().into();
        }
    }
    if let Some(encounter) = &game.encounter {
        result["encounter"] = json!(encounter.id);
        result["seed"] = encounter.seed.into();
        result["world_size"] = json!([game.world.map().width(), game.world.map().height()]);
        result["unplaced_monsters"] = game.world.unplaced_monsters().into();
    }
    if game.has_armor_kit() {
        result["armor_kit"] = true.into();
    }
    if game.has_water_kit() {
        result["water_kit"] = true.into();
    }
    if let Some(survivor) = game.world.survivor() {
        result["weapon_wear"] = json!(match game.world.weapon_wear() {
            WeaponWear::Legacy => WeaponWear::Off,
            mode => mode,
        });
        if !game.world.last_rust().is_empty() {
            result["last_rust"] = json!(game.world.last_rust());
        }
        if let Some(wear) = game.world.last_weapon_wear() {
            result["last_weapon_wear"] = json!({
                "id": game.world.item_id(wear.kind),
                "instance": wear.id,
                "destroyed": wear.destroyed,
            });
            let parts = game.world.last_weapon_parts();
            if !parts.is_empty() {
                result["last_weapon_wear"]["parts"] = parts
                    .iter()
                    .map(|p| json!({"id": p.kind, "count": p.count, "fate": p.fate}))
                    .collect();
            }
        }
        let load = game.world.load();
        result["load"] = json!({
            "weight_mg": load.weight_mg, "capacity_mg": load.capacity_mg,
            "volume_ml": load.volume_ml, "storage_ml": load.storage_ml,
            "speed": game.world.speed()
        });
        if game.world.base_speed() != crt_core::MOVES_PER_TURN {
            result["load"]["base_speed"] = game.world.base_speed().into();
        }
        result["survival"] = true.into();
        result["survivor"] = json!(survivor);
        result["survivor"]["stamina_max"] = game.world.stamina_max().into();
        result["movement"] = json!({
            "mode": if game.world.is_riding() { "ride" } else if game.world.is_running() { "run" } else { "walk" },
            "can_run": game.world.can_run(),
            "auto_stopped": game.world.stopped_running(),
        });
        if game.world.mutations_enabled() {
            let w = &game.world;
            result["powers"] = json!({
                "mutations": w.mutations().map(|m| &m.id).collect::<Vec<_>>(),
                "effects": w.mutation_effects(),
                "power_j": w.bionic_power_j(),
                "capacity_j": w.bionic_capacity_j(),
                "installed": w.installed_bionics().map(|(b,n)|json!({
                    "id":b.id,"count":n,"active":w.bionic_active(&b.id)
                })).collect::<Vec<_>>(),
                "report": game.campaign.as_ref().and_then(|c| c.powers_report.as_ref())
            });
            if w.mutation_powers_enabled() {
                result["powers"]["abilities"] = json!(w
                    .mutation_powers()
                    .map(|(id, power)| json!({
                        "id":id,"powered":w.mutation_powered(id),"power":power,
                        "moves":w.mutation_use_cost(id),"upkeep_in":w.mutation_upkeep_in(id),
                    }))
                    .collect::<Vec<_>>());
            }
            if w.mutation_progression() {
                result["powers"]["progression"] = json!({
                    "scores":w.mutation_scores(),
                    "threshold":w.mutation_threshold().map(|(id,tier)|json!({"category":id,"tier":tier})),
                    "modifiers":w.mutation_modifiers(),
                    "syringe":w.has_syringe(),
                });
            }
            if w.smart_purification_enabled() {
                result["powers"]["purification"] = json!({
                    "shot":w.smart_purifier(),
                    "targets":w.purification_targets(),
                    "last":w.last_purified(),
                    "accepts_mutagen":w.accepts_mutagen(),
                });
            }
            if let Some(fuels) = w.implant_fuel() {
                result["powers"]["implant_fuel"] = json!(fuels);
                result["powers"]["implant_heat"] = json!(w.implant_heat());
            }
            if let Some(sign) = w.implant_sign() {
                result["powers"]["implant_sign"] = json!(sign);
            }
            if w.surgery_enabled() {
                result["powers"]["surgery"] = json!({
                    "autodoc":w.at_autodoc(),
                    "last":w.last_surgery(),
                    "grid_kj":w.implant_grid_limit()
                });
            }
            if w.magic_enabled() {
                result["powers"]["magic"] = json!({
                    "mana":w.mana(),"max_mana":w.max_mana(),
                    "known":w.known_spells().map(|(s,n)|(&s.id,n)).collect::<std::collections::BTreeMap<_,_>>()
                });
                if w.spell_progression() {
                    let magic = &mut result["powers"]["magic"];
                    magic["progress"] = json!(w
                        .known_spells()
                        .map(|(s, _)| (&s.id, w.spell_progress(&s.id)))
                        .collect::<std::collections::BTreeMap<_, _>>());
                    if let Some(classes) = w.spell_classes() {
                        magic["classes"] = json!(classes);
                    }
                    if let Some(spells) = w.inactive_class_spells() {
                        magic["inactive_class_spells"] = json!(spells);
                    }
                    magic["effects"] = json!(w.spell_effects());
                    if w.arcana_enabled() {
                        magic["arcana"] = json!({
                            "supported":w.playable_spells().count(),
                            "allies": w.npcs().filter(|n| !w.companion_spells(n.id).is_empty()).map(|n|json!({"id":n.id,"effects":w.companion_spells(n.id)})).collect::<Vec<_>>(),
                            "creations":w.instances().filter_map(|it|Some(json!({"instance":it.id,"effect":w.conjuration(it.id)?}))).collect::<Vec<_>>(),
                            "summons":w.monsters().iter().filter(|m|m.summon_until().is_some()&&sight.can_see(m.position)).map(|m|json!({"id":m.kind.id(),"position":m.position,"until":m.summon_until().filter(|&end|end!=u64::MAX),"attitude":w.monster_attitude(m)})).collect::<Vec<_>>()
                        });
                    }
                    magic["affected"] = json!(w
                        .monsters()
                        .iter()
                        .filter(|m| !m.spell_effects().is_empty() && sight.can_see(m.position))
                        .map(|m| json!({"position":m.position,"effects":m.spell_effects()}))
                        .collect::<Vec<_>>());
                }
            }
        }
        if game.world.monster_tactics_enabled() {
            let world = &game.world;
            result["tactics"] = json!({
                "grabbed":world.grabbed(),
                "last_attack":world.last_special_attack(),
                "styles":world.known_styles().map(|s| &s.id).collect::<Vec<_>>(),
                "style":world.martial_style().map(|s| &s.id),
                "techniques":world.available_techniques().map(|t| &t.id).collect::<Vec<_>>(),
                "technique":world.active_technique().map(|t| &t.id),
                "counter":world.last_counter().map(|t| &t.id),
                "corpses":world.corpses().filter(|body| sight.can_see(body.position)).collect::<Vec<_>>(),
                "report":game.campaign.as_ref().and_then(|c| c.tactics_report)
            });
            let modifiers = world.native_modifiers().collect::<Vec<_>>();
            if !modifiers.is_empty() {
                result["tactics"]["native_modifiers"] = json!(modifiers);
                let symptoms = modifiers
                    .into_iter()
                    .filter_map(|m| {
                        let kinds = world.modifier_symptoms(m);
                        (!kinds.is_empty()).then(|| json!({"id":m.id,"part":m.part,"kinds":kinds}))
                    })
                    .collect::<Vec<_>>();
                if !symptoms.is_empty() {
                    result["tactics"]["possible_symptoms"] = json!(symptoms);
                }
            }
            if world.blind_moves() > 0 {
                result["tactics"]["blind_moves"] = world.blind_moves().into();
            }
            if world.native_invisible_moves() > 0 {
                result["tactics"]["invisible_moves"] = world.native_invisible_moves().into();
            }
            if world.webbed() > 0 {
                result["tactics"]["webbed"] = world.webbed().into();
                result["tactics"]["web_speed_penalty"] = world.web_speed_penalty().into();
            }
            if world.advanced_tactics_enabled() {
                if world.combat_effects_enabled() {
                    result["tactics"]["buffs"] = json!(world.martial_buffs());
                    result["tactics"]["conditions"] = json!(world.combat_conditions());
                }
                if world.martial_techniques_enabled() {
                    result["tactics"]["selected_technique"] =
                        json!(world.selected_technique().map(|t| &t.id));
                    let [arms, legs] = world.martial_plating();
                    result["tactics"]["plating"] = json!({"arms":arms,"legs":legs});
                    result["tactics"]["technique_requirements"] = world
                        .technique_choices()
                        .filter(|t| t.requirements.conditional())
                        .map(|t| {
                            json!({
                                "id": t.id,
                                "ready": world.available_techniques().any(|ready|ready.id==t.id),
                                "unarmed": t.unarmed, "melee": t.melee,
                                "critical_only":t.effects.critical_only,
                                "cost_percent": t.cost_percent,
                                "conditions":t.requirements
                            })
                        })
                        .collect();
                }
                if world.martial_conditions_enabled() {
                    result["tactics"]["martial_conditions"] = json!({
                        "force_unarmed": world.force_unarmed(),
                        "working_arms": world.working_arms(),
                        "natural_attack_hands": world.melee_natural_hands(),
                        "unarmed_damage_techniques":world.available_techniques().filter(|t|t.force_unarmed).map(|t| &t.id).collect::<Vec<_>>()
                    });
                }
                if world.technique_checks_enabled() {
                    // Never expose unsupported effects as player-facing moves.
                    result["tactics"]["character_techniques"] = json!(world
                        .character_techniques()
                        .filter(|t| t.supported_for_selection() || t.permits_counter(true))
                        .map(|t| &t.id)
                        .collect::<Vec<_>>());
                }
                if world.martial_selection_enabled() {
                    result["tactics"]["automatic_techniques"] = json!(world.automatic_techniques());
                    result["tactics"]["weapon_techniques"] =
                        json!(world.weapon_techniques().map(|t| &t.id).collect::<Vec<_>>());
                    result["tactics"]["miss_recovery"] =
                        json!(world.miss_recovery().map(|t| &t.id));
                    result["tactics"]["selection_rules"] = world
                        .technique_choices()
                        .chain(world.weapon_techniques())
                        .map(|t| {
                            let mut rule = json!({"id": t.id, "weighting":t.selection.weighting,
                                "normal": t.permits_hit(false), "critical":t.permits_hit(true),
                                "miss_recovery": t.selection.miss_recovery,
                                "dodge_counter": t.dodge_counter, "block_counter": t.block_counter});
                            if world.technique_checks_enabled() {
                                rule["armed_target"] = json!(t.effects.disarm);
                                rule["unarmed_strike"] = json!(t.effects.take_weapon);
                                if t.dodge_counter || t.block_counter {
                                    rule["ordinary_counter"] = json!(t.permits_counter(false));
                                }
                            }
                            rule
                        })
                        .collect();
                }
                result["tactics"]["last_attacker"] = json!(world.last_special_attacker());
                let named = world
                    .attack_notices()
                    .map(|n| json!({"attacker": n.attacker, "attack": n.attack}))
                    .collect::<Vec<_>>();
                if !named.is_empty() {
                    result["tactics"]["named_attacks"] = json!(named);
                }
                result["tactics"]["pursuers"] = world.approaching_monsters().into();
            }
        }
        if game.world.mobility_enabled() {
            if let Some(animal) = game.world.ridden_animal() {
                result["movement"]["mount"] = json!({
                    "id": animal.kind.id(), "hp": animal.hp, "speed": game.world.riding_speed(),
                    "saddled": animal.saddled(), "webbed": animal.webbed(),
                });
            }
            if game.world.native_mount_fear_enabled() {
                let world = &game.world;
                if let Some(mount) = world.ridden_animal() {
                    let riding = &mut result["movement"]["mount"];
                    riding["combat_mount"] = mount.has_monster_flag("COMBAT_MOUNT").into();
                    riding["training_level"] = mount.training_level().into();
                    if world.native_mounted_combat_enabled() {
                        riding["dodge_penalty"] = world.mounted_dodge_penalty().into();
                    }
                    riding["max_spook_chance"] = controls::riding::max_spook_chance(world).into();
                    riding["refused_directions"] =
                        json!(controls::riding::refused_directions(world));
                }
                let current = world.mounted_dodge_penalty();
                let next_turn = world.next_mounted_dodge_penalty();
                if current != next_turn {
                    result["movement"]["mount_dodge_change"] = json!({
                        "current": current, "next_turn": next_turn,
                    });
                }
                result["movement"]["mount_refusal"] = world.last_mount_refusal().into();
                if let Some(fall) = world.last_mount_fall() {
                    result["movement"]["mount_fall"] = json!({
                        "from": [fall.from.x, fall.from.y], "to": [fall.to.x, fall.to.y],
                        "damage": fall.damage, "body_part": fall.body_part.id(), "foot": fall.foot, "moves": fall.moves,
                    });
                }
            }
            if let Some(activity) = game.world.animal_work() {
                result["movement"]["animal_work"] = json!(activity);
            }
            if game.world.in_wave(crt_core::gates::B_ACTIVITY_WORK) {
                if let Some((item, action, remaining)) = game.world.pending_item_work() {
                    result["pending_work"] = json!({
                        "item": item,
                        "action": action,
                        "remaining": remaining,
                    });
                }
            }
            if let Some(mount) = game
                .world
                .ridden_animal()
                .filter(|_| game.world.native_companions_enabled())
            {
                result["movement"]["rider_hit_denominator"] =
                    json!(game.world.rider_hit_denominator());
                if let Some(mech) = game.world.mech_status(mount) {
                    result["movement"]["mech"] = json!(mech);
                }
            }
            if let Some(activity) = game.world.pet_stash_activity() {
                result["movement"]["pet_stash_activity"] = json!(activity);
            }
            result["movement"]["posture"] = json!(game.world.posture());
            result["movement"]["swimming"] = json!(game.world.swimming());
            result["movement"]["swim_cost"] = json!(game.world.swim_cost());
            result["movement"]["oxygen"] = json!(game.world.oxygen());
            result["current_build"] = json!(game.world.current_build());
        }
        if let Some(health) = game.world.injuries() {
            let parts: serde_json::Map<_, _> = health
                .parts()
                .map(|(part, state)| (part.id().to_owned(), json!(state)))
                .collect();
            let world = &game.world;
            result["injuries"] = json!({
                "parts": parts,
                "pain": health.pain(),
                "last_treated": world.last_treated(),
                "treatment_target": health.treatment_target(),
            });
            result["movement"]["floor_walk_cost"] = world
                .elapsed_cost(world.movement_cost(crt_core::MOVES_PER_TURN, false, false))
                .into();
        }
        result["hp"] = game.world.hp().into();
        result["kills"] = game.world.kills().into();
        let armor = game
            .world
            .armor()
            .and_then(|item| game.world.armor_stats(item));
        let covers: Vec<_> = BodyPart::ALL
            .into_iter()
            .filter(|&part| armor.is_some_and(|stats| stats.covers(part)))
            .map(BodyPart::id)
            .collect();
        result["equipment"] = json!({
            "weapon": game.world.weapon().map(|i| game.world.item_id(i)),
            "armor": game.world.armor().map(|i| game.world.item_id(i)),
            "attack_damage": game.world.attack_damage(),
            "attack_cost": game.world.elapsed_cost(game.world.attack_cost()),
            "stamina_cost": game.world.stamina_cost(),
            "reach": game.world.reach(),
            "protection": game.world.protection(),
            "coverage": armor.map_or(0, |stats| stats.coverage),
            "covers": covers,
        });
        let world = &game.world;
        if world.weapon_attacks_enabled() {
            result["equipment"]["weapon_attacks"] = json!({
                "selected": world.selected_weapon_attack().map(|a| &a.id),
                "options": world.weapon_attacks().map(|a| json!({
                    "id": a.id, "to_hit": a.to_hit,
                    "min_range": a.min_range.max(1),
                    "max_range": a.max_range.unwrap_or(u16::MAX).min(u16::from(world.reach())),
                    "damage": world.weapon_attack_damage(&a.id),
                })).collect::<Vec<_>>(),
            });
        }
        if world.ranged_enabled() {
            result["ranged"] = true.into();
            result["ranged_report"] = json!(world.ranged_report());
            if let Some(event) = world.gun_event() {
                result["gun_event"] = json!(event);
            }
            result["recoil"] = world.recoil().into();
            result["aim_target"] = json!(world.aim_target());
            result["active_explosives"] = json!(world.active_explosives());
            result["reload_cost"] = json!(world.reload_cost().map(|cost| world.elapsed_cost(cost)));
            result["equipment"]["ranged"] = world
                .wielded_ranged()
                .map(|gun| gun_report(world, world.firing_weapon_id().expect("wielded gun"), gun))
                .unwrap_or_default();
        }
        if world.combat_enabled() {
            result["combat"] = true.into();
            result["combat_report"] = json!(world.combat_report());
            if !world.flame_deaths().is_empty() {
                result["flame_deaths"] = json!(world.flame_deaths());
            }
            if let Some(toll) = world.blast_toll() {
                result["blast_toll"] = json!(toll);
            }
            result["equipment"]["worn"] = world
                .worn_armor_ids()
                .map(serde_json::Value::from)
                .collect();
            result["equipment"]["torso_encumbrance"] =
                world.clothing_encumbrance(BodyPart::Torso).into();
        }
        if world.combat_enabled()
            || game.has_armor_kit()
            || world.gloves_instance().is_some()
            || world.shield_instance().is_some()
            || game
                .extra_item()
                .is_some_and(|item| world.armor_stats(item).is_some())
        {
            let item_id = |id| world.instance(id).map(|it| world.item_id(it.kind));
            let gear = &mut result["equipment"];
            gear["gloves"] = json!(world.gloves_instance().and_then(item_id));
            gear["shield"] = json!(world.shield_instance().and_then(item_id));
            gear["shield_side"] = json!(world.shield_side());
            if let Some(id) = world.blocking_instance() {
                gear["block"] = json!({
                    "instance": id, "item": item_id(id),
                    "projectile_torso": world.projectile_block_chance(BodyPart::Torso),
                    "projectile_leg": world.projectile_block_chance(BodyPart::LegL),
                });
            }
            gear["encumbrance"] = json!({
                "hand_l": world.hand_encumbrance(Side::Left),
                "hand_r": world.hand_encumbrance(Side::Right),
                "arm_l": world.arm_encumbrance(Side::Left),
                "arm_r": world.arm_encumbrance(Side::Right),
            });
        }
        if let Some(part) = game.world.last_hit_part() {
            result["last_hit"] = json!({
                "part": part.id(),
                "blocked": game.world.last_hit_blocked(),
            });
        }
        let actors = if game.encounter.is_some() || game.in_sector() || game.campaign.is_some() {
            "monsters"
        } else {
            "zombies"
        };
        result[actors] = world
            .monsters()
            .iter()
            .filter(|m| !world.from_horde(m) || sight.can_see(m.position))
            .map(|m| {
                let mut actor = json!({
                    "id": m.kind.id(), "position": [m.position.x,m.position.y], "hp": m.hp,
                });
                if game.encounter.is_some() || game.in_sector() || game.campaign.is_some() {
                    actor["attitude"] = json!(world.monster_attitude(m));
                    let original = world.mission_monster_name(m);
                    if let Some(name) = original {
                        actor["name"] = json!(name);
                    }
                    if world.native_pet_orders_enabled() && sight.can_see(m.position) {
                        if let Some(name) = world.pet_display_name(m) {
                            actor["name"] = json!(name);
                        }
                        if let Some(name) = m.pet_nickname() {
                            actor["nickname"] = json!(name);
                            if let Some(earlier) = original.or_else(|| m.pet_name()) {
                                actor["original_name"] = json!(earlier);
                            }
                        }
                    }
                }
                if world.senses_enabled() {
                    actor["visible"] = sight.can_see(m.position).into();
                    actor["sound"] = world.sound_at(m.position).into();
                    actor["scent"] = world.scent_at(m.position).into();
                }
                if world.animal_mounts_enabled() && m.is_animal_mount() && sight.can_see(m.position)
                {
                    actor["saddled"] = m.saddled().into();
                    actor["ridden"] = (m.position == world.player()).into();
                }
                if world.native_pet_training_enabled() && m.training_level() > 0 && sight.can_see(m.position) {
                    actor["training_level"] = m.training_level().into();
                    actor["max_hp"] = m.max_hp().into();
                }
                if (world.native_pet_push_enabled()
                    || world.monster_guns_enabled()
                    || world.in_wave(crt_core::gates::B_MONSTER_CLOCKS))
                    && m.move_debt_hundredths() != 0
                    && sight.can_see(m.position)
                {
                    actor["move_debt_hundredths"] = m.move_debt_hundredths().into();
                }
                if world.in_wave(crt_core::gates::B_MONSTER_CLOCKS) && sight.can_see(m.position) {
                    let dormant: Vec<_> = world
                        .monster_dormant_effects(m)
                        .map(|e| {
                            let mut row = json!({
                                "id": e.id,
                                "part": e.part,
                                "intensity": e.intensity,
                            });
                            match e.remaining_seconds {
                                Some(seconds) => row["seconds"] = seconds.into(),
                                None => row["permanent"] = true.into(),
                            }
                            row
                        })
                        .collect();
                    if !dormant.is_empty() {
                        actor["dormant_effects"] = json!(dormant);
                    }
                }
                if let Some(mech) = world.mech_status(m) {
                    actor["mech"] = json!(mech);
                    actor["ridden"] = (m.position == world.player()).into();
                }
                if let Some(stock) = world.visible_livestock(m) {
                    actor["livestock"] = json!(stock);
                }
                if let Some(bond) = world.pet_bond(m) {
                    actor["pet_bond"] = json!(bond);
                }
                if let Some(armor) = world.pet_armor(m) {
                    actor["pet_armor"] = json!(armor);
                }
                if let Some(bag) = world.pet_bag(m) {
                    actor["bag"] = json!(bag);
                }
                if let Some(leash) = world.pet_leash(m) {
                    actor["leash"] = json!({
                        "leashed":leash.leashed,
                        "tied":leash.tied,
                        "leading":leash.leading,
                        "rope":leash.rope,
                        "native_rope":leash.native_rope,
                    });
                }
                if let Some(following) = world.native_animal_following(m) {
                    actor["following"] = following.into();
                }
                if m.is_docile() {
                    actor["docile"] = true.into();
                }
                if world.native_robot_controls_enabled() && (m.native_speed().is_some() || m.deployed_robot()) {
                    actor["robot"] = json!({
                        "friendly": m.bn_friendly(),
                        "pet_seconds": m.pet_effect_seconds(),
                        "paid_seconds": world.paid_bot_seconds(m),
                    });
                    if let Some(payload) = world.robot_payload(m) {
                        actor["robot_payload"] = json!(payload);
                    }
                    if world.native_robot_items_enabled() {
                        let ammo = world.robot_ammo(m);
                        if m.definition.is_some_and(|d| d.reloadable_ammo()) || !ammo.is_empty() {
                            actor["robot_ammo"] = json!(ammo);
                        }
                    }
                }
                if let Some(care) = world.animal_care(m) {
                    actor["animal_care"] = json!(care);
                    if world.native_mount_fear_enabled() {
                        actor["combat_mount"] = m.has_monster_flag("COMBAT_MOUNT").into();
                    }
                }
                if world.native_mount_fear_enabled() && world.is_riding() {
                    let chance = world.mount_spook_chance(m);
                    if chance > 0.0 {
                        actor["mount_spook_chance"] = chance.into();
                    }
                }
                if world.monster_tactics_enabled() && sight.can_see(m.position) {
                    if let Some(left) = world.temporary_friendship_moves(m) {
                        actor["temporary_friendship_moves"] = left.into();
                    }
                    let guns = world.monster_gun_status(m);
                    if !guns.is_empty() {
                        actor["gun_attacks"] = json!(guns);
                    }
                    let blind = m.native_blind_moves(world.elapsed_moves());
                    if blind > 0 {
                        actor["blind_moves"] = blind.into();
                    }
                    if m.burning_until() > world.elapsed_moves() {
                        actor["burning_moves"] = (m.burning_until() - world.elapsed_moves()).into();
                    }
                    let states = world.monster_conditions(m);
                    if !states.is_empty() {
                        actor["conditions"] = serde_json::json!(states);
                    }
                    if let Some(binding) = m.bound() {
                        actor["tied"] = serde_json::json!(binding);
                    }
                    if m.sap_until() > world.elapsed_moves() {
                        actor["sap_moves"] = (m.sap_until() - world.elapsed_moves()).into();
                    }
                    if m.webbed() > 0 {
                        actor["webbed"] = m.webbed().into();
                    }
                    if let Some(def) = world.monster_definition(m.kind) {
                        let cooldowns = def
                            .tactics
                            .available_with_projectiles(
                                world.advanced_tactics_enabled(),
                                world.combat_effects_enabled(),
                                world.native_companion_actions_enabled(),
                            )
                            .map(|(&attack, _)| {
                                let left = m
                                    .special_ready_at(attack)
                                    .unwrap_or_default()
                                    .saturating_sub(world.elapsed_moves());
                                (attack, left)
                            })
                            .collect::<std::collections::BTreeMap<_, _>>();
                        if let Some(day) = m.native_upgrade_time() {
                            if day>=0 || m.native_upgrades_enabled(){
                                actor["evolution"]=json!({"upgrade_time":day, "upgrades":m.native_upgrades_enabled()});
                            }
                        }
                        if let Some(speed) = m.offspring_speed() {
                            actor["base_speed"] = speed.into();
                            actor["max_hp"] = m.max_hp().into();
                            actor["offspring"] = true.into();
                        }
                        if let Some(speed) = m.native_speed() {
                            actor["base_speed"] = speed.into();
                            actor["disabled_attacks"] = json!(cooldowns
                                .keys()
                                .copied()
                                .filter(|&k| m.special_disabled(k))
                                .collect::<Vec<_>>());
                        }
                        actor["special_cooldowns"] = json!(cooldowns);
                        let named = world
                            .named_attack_clocks(m)
                            .map(|c| (c.attack, json!({"left": c.left, "off": c.off})))
                            .collect::<std::collections::BTreeMap<_, _>>();
                        if !named.is_empty() {
                            actor["named_attacks"] = json!(named);
                        }
                        if world.advanced_tactics_enabled() {
                            let now = world.elapsed_moves();
                            actor["combat_status"] = json!({
                                "origin":world.monster_origin(m),
                                "armed":m.armed(),
                                "disarmed":m.disarmed(),
                                "stun_moves":m.stunned_until().saturating_sub(now),
                                "down_moves":m.down_until().saturating_sub(now),
                                "rally":m.rally_destination(now)
                            });
                            if let Some(until) = m.retreat_until() {
                                actor["combat_status"]["retreat_moves"] =
                                    until.saturating_sub(now).into();
                            }
                        }
                    }
                }
                if world.combat_enabled() {
                    actor["bleeding"] = m.bleeding.into();
                    actor["bleed_seconds"] = m.bleed_seconds.into();
                }
                actor
            })
            .collect();
    }
    if game.survival || game.world.manual_pickup() {
        result["item_instances"] = game
            .world
            .instances()
            .map(|it| {
                let mut instance = json!({
                    "instance": it.id,
                    "id": game.world.item_id(it.kind),
                    "position": it.position.map(|p| [p.x, p.y]),
                    "count": it.count,
                    "equipped": it.equipped,
                });
                if let Some(radii) = game.world.pulse_radii(it.kind) {
                    instance["pulse_radii"] = json!(radii);
                }
                if let Some(payload) = game.world.payload(it.kind) {
                    instance["payload"] = json!(payload);
                }
                if let Some(damage) = game.world.wreck_damage(it.id) {
                    instance["wreck_damage"] = damage.into();
                }
                if let Some(state) = game.world.robot_item(it.id) {
                    instance["robot"] = json!(state);
                }
                if game.survival {
                    if let Some(owner) = it.position.and_then(|p| game.world.map().faction_owner(p)) {
                        instance["faction_owner"] = json!(owner);
                    }
                    instance["handling_cost"] = json!(game.world.handling_cost(it.id));
                    instance["two_handed"] = json!(game.world.is_two_handed(it.id));
                    if let Some(stats) = game.world.armor_instance_stats(it.id) {
                        let side = if it.equipped && stats.is_shield() {
                            game.world.shield_side()
                        } else {
                            None
                        };
                        instance["armor"] = armor_report(stats, side);
                        if game.world.tailoring_enabled() {
                            instance["armor"]["alterations"] =
                                json!(game.world.garment_adjustments(it.id));
                            if let Some(multiplier) =
                                game.world.garment_size_multiplier(it.id).filter(|&n| n > 1)
                            {
                                instance["armor"]["size_multiplier"] = json!(multiplier);
                            }
                        }
                        if let Some(profile) = game
                            .world
                            .armor_instance_profile(it.id)
                            .filter(|_| game.world.combat_enabled())
                        {
                            armor_details(
                                &mut instance["armor"],
                                profile,
                                game.world.armor_damage(it.id).expect("armor"),
                            );
                        }
                    }
                }
                if game.world.senses_enabled() {
                    instance["visible"] =
                        it.position.map_or(true, |p| sight.can_see(p)).into();
                }
                if game.recipes().is_some() {
                    if let Some(charges) = game.world.pack_charges(it.id) {
                        instance["pack_charges"] = charges.into();
                    }
                }
                if game.training().is_some() {
                    if let Some(charges) = game.world.tool_charges(it.id) {
                        instance["tool_charges"] = charges.into();
                    }
                }
                if let Some(mask) = game.world.gas_mask(it.id) {
                    instance["gas_mask"] = json!(mask);
                }
                if let Some(food) = game.world.food(it.id) {
                    let mut value = json!(food);
                    value["item"] = game.world.item_id(food.kind).into();
                    value["effective_kcal"] = food.stats.effective_kcal().into();
                    value["remaining_seconds"] = json!(food.remaining_seconds());
                    value["consume_moves"] = json!(game.world.consume_cost(it.id));
                    if let Some(meal) = game.world.meal_preview(it.id) {
                        value["meal"] = json!(meal);
                    }
                    if let Some(medicine) = game.world.medicine(food.kind) {
                        value["medicine"] = json!(medicine);
                        if let Some(next) = game.world.after_consuming(it.id) {
                            value["after_dose"] = json!({
                                "disease":next.disease,
                                "parasites":next.parasites,
                                "health":next.health,
                                "thirst":next.thirst,
                            });
                            if let Some(i) = next.infestation {
                                value["after_dose"]["infestation"] = json!({
                                    "tapeworm": i.tapeworm, "bloodworms": i.bloodworms,
                                    "brainworms": i.brainworms, "paincysts": i.paincysts,
                                });
                                if medicine == crt_core::Medicine::Antiparasitic {
                                    let count = if game.world.has_mutation("NOPAIN") {
                                        0
                                    } else {
                                        game.world.needs().expect("medicine").treatment_pain_rolls()
                                    };
                                    value["after_dose"]["pain_range"] =
                                        json!([8 * count, 24 * count]);
                                }
                            }
                        }
                    }
                    if let Some(plan) = game.world.water_purification(it.id) {
                        value["purification"] = json!(plan);
                    }
                    instance["food"] = value;
                }
                if game.world.ranged_enabled() {
                    let world = &game.world;
                    if let Some(gun) = world.ranged_weapon(it.id) {
                        instance["gun"] = gun_report(world, it.id, gun);
                    }
                    if world.advanced_gun_mods_enabled() && world.map().catalog().gun_mod_stats(it.kind).is_some_and(|part|part.needs_installation_roll(world.burst_fire_enabled())) {
                        instance["installation"] = json!({
                            "manual":world.gun_mod_odds(it.id,None).ok(),
                            "firearm":world.gun_mod_odds(it.id,Some(crt_core::GunModKit::Firearm)).ok(),
                            "gunsmith":world.gun_mod_odds(it.id,Some(crt_core::GunModKit::Gunsmith)).ok(),
                            "blocked":world.gun_mod_cost(it.id,false).err().and_then(|outcome| if let crt_core::Outcome::GunModBlocked(reason) = outcome { Some(reason) }else{ None }),
                        });
                    }
                    if let Some((damage,limit)) = world.gun_mod_damage(it.id) {
                        instance["gun_mod_wear"] = json!({"damage":damage,"max_damage":limit});
                    }
                    if let Some(count) = world.loose_rounds(it.id) {
                        instance["rounds"] = count.into();
                    }
                    if let Some((ammo, rounds)) = world.magazine_load(it.id) {
                        instance["ammo"] = world.item_id(ammo).into();
                        instance["rounds"] = rounds.into();
                    }
                    let (weight, volume) = world.dimensions(it);
                    instance["weight_mg"] = weight.into();
                    instance["volume_ml"] = volume.into();
                }
                if let Some((uid, hp)) = game.world.caged_cat(it.id) {
                    instance["caged_cat"] = json!({"id":"mon_cat", "native_uid":uid, "hp":hp});
                }
                if let Some(m) = game.world.carried_creature(it.id) {
                    instance["contains"] = json!({"id": m.kind.id(),
                        "name": game.world.creature_name(m), "hp": m.hp, "max_hp": m.max_hp()});
                }
                if let Some(recipe) = game.world.crafted_from(it.id) {
                    instance["crafted_from"] = json!(recipe);
                }
                if let Some(condition) = game.world.weapon_condition(it.id) {
                    instance["weapon_condition"] = json!(condition);
                    if game.world.combat_enabled() {
                        let def = game.world.item_definition(it.kind).expect("weapon");
                        let (edge, damage) = game.world.instance_weapon_attack(it.id).map_or_else(
                            || (def.edge_type(), def.cutting_at_level(condition.level)),
                            |a| (a.edge(), a.amount(a.edge(), condition.level)),
                        );
                        instance["weapon_condition"]["edge"] = json!(edge);
                        instance["weapon_condition"]["edge_damage"] = damage.into();
                    }
                    if game.world.reinforced(it.id) {
                        instance["weapon_condition"]["reinforced"] = true.into();
                    }
                    instance["wear_one_in"] = json!(game.world.instance_wear_chance(it.id));
                }
                if let Some(cell) = game.world.battery(it.id) {
                    instance["battery"] = json!(cell);
                }
                if let Some(slot) = game
                    .world
                    .item_definition(it.kind)
                    .and_then(|d| d.container)
                {
                    let (weight, volume) = game.world.dimensions(it);
                    instance["weight_mg"] = weight.into();
                    instance["volume_ml"] = volume.into();
                    instance["capacity_ml"] = slot.capacity_ml.into();
                    instance["contents"] = game
                        .world
                        .contents(it.id)
                        .map(|s| {
                            let liquid = game.world.item_definition(s.kind).expect("placed liquid");
                            let mut contents = json!({
                                "instance": s.id,
                                "id": game.world.item_id(s.kind),
                                "charges": s.charges,
                                "volume_ml": liquid.volume_for(s.charges),
                                "weight_mg": liquid.weight_for(s.charges),
                            });
                            if s.poison > 0 {
                                contents["poison"] = s.poison.into();
                            }
                            contents
                        })
                        .into();
                }
                instance
            })
            .collect();
    }
    for (item, count) in game.world.inventory() {
        result["inventory"][game.world.item_id(item)] = count.into();
    }
    result
}

#[cfg(test)]
mod cli_tests {
    use super::tutorial_allows_flag;

    /// What: `--tutorial` accepts `--web` alongside `--graphics`/`--lang`/save
    /// flags while still rejecting unrelated campaign options.
    /// Why: `tutorial_alone` previously rejected `--tutorial --web` even though
    /// the Web client shows the goals too.
    /// How: check `tutorial_allows_flag` on allowed and disallowed CLI flags.
    #[test]
    fn tutorial_allows_web_flag() {
        assert!(tutorial_allows_flag(Some("--web")));
        assert!(tutorial_allows_flag(Some("--web-allow-remote")));
        assert!(tutorial_allows_flag(Some("--graphics")));
        assert!(tutorial_allows_flag(Some("--lang")));
        assert!(!tutorial_allows_flag(Some("--campaign")));
    }
}
