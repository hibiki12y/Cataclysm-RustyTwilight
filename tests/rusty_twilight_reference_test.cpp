#include "active_tile_data_def.h"
#include "activity_handlers.h"
#include "all_enum_values.h"
#include "anatomy.h"
#include "avatar.h"
#include "avatar_functions.h"
#include "bionics.h"
#include "cached_options.h"
#include "calendar.h"
#include "cata_utility.h"
#include "catch/catch.hpp"
#include "character_effects.h"
#include "construction.h"
#include "craft/recipe_dictionary.h"
#include "effect.h"
#include "enchantments/enchantment.h"
#include "flag.h"
#include "game.h"
#include "game/bodypart.h"
#include "game/damage.h"
#include "game/mission.h"
#include "game/monfaction.h"
#include "game_constants.h"
#include "gun_mode.h"
#include "item.h"
#include "item/ammo_effect.h"
#include "item/drop_token.h"
#include "item/fault.h"
#include "item/harvest.h"
#include "item_factory.h"
#include "item_group.h"
#include "itype.h"
#include "iuse_actor.h"
#include "json.h"
#include "magic/magic.h"
#include "map/field_type.h"
#include "map/map.h"
#include "map/mapbuffer.h"
#include "map/mapdata.h"
#include "map/submap.h"
#include "map/wind_tile.h"
#include "map_helpers.h"
#include "mapgen/mapgen.h"
#include "mapgen/mapgen_constructor.h"
#include "mapgen/mapgen_functions.h"
#include "mapgen/mapgendata.h"
#include "martialarts.h"
#include "math/line.h"
#include "math/rng_scope.h"
#include "mattack_actors.h"
#include "mattack_common.h"
#include "melee.h"
#include "mondefense.h"
#include "monster.h"
#include "monstergenerator.h"
#include "morale_types.h"
#include "mtype.h"
#include "mutation.h"
#include "npc.h"
#include "npc_class.h"
#include "options.h"
#include "options_helpers.h"
#include "output.h"
#include "overmap/omdata.h"
#include "overmap/overmap.h"
#include "pickup.h"
#include "pickup_token.h"
#include "player_activity.h"
#include "player_helpers.h"
#include "profession.h"
#include "projectile.h"
#include "ranged.h"
#include "recipe.h"
#include "reload/reload.h"
#include "requirements.h"
#include "scenario.h"
#include "skill.h"
#include "sounds.h"
#include "start_location.h"
#include "state_helpers.h"
#include "type_id.h"
#include "units.h"
#include "units_energy.h"
#include "units_mass.h"
#include "utils/enum_conversions.h"
#include "utils/path_info.h"
#include "utils/string_formatter.h"
#include "utils/string_utils.h"
#include "vehicle/veh_type.h"
#include "weather/weather_type.h"

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <fstream>
#include <limits>
#include <map>
#include <memory>
#include <optional>
#include <ranges>
#include <set>
#include <sstream>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

/// With an equal-sized attacker and a neutral hit roll, only positive middle weights
/// participate in anatomy::select_body_part. Export hundredths to match CRT's integer draws.
auto hit_parts() -> std::vector<bodypart_id> {
    namespace ranges = std::ranges;
    using namespace std::views;
    return human_anatomy->get_bodyparts()
         | filter([](const auto& part) { return part->hit_size_relative[1] > 0.0f; })
         | ranges::to<std::vector>();
}

/// Read finalized items, including coverage on each possible target and an unmodified
/// weapon's reach for the fresh avatar created by clear_all_state.
auto write_items(JsonOut& json) -> void {
    const auto battery = itype_id("medium_battery_cell");
    const auto bandages = itype_id("bandages");
    REQUIRE(battery.is_valid());
    REQUIRE(battery->magazine.get() != nullptr);
    REQUIRE(bandages.is_valid());
    REQUIRE(bandages->comestible.get() != nullptr);
    const auto* use = bandages->get_use("heal");
    REQUIRE(use != nullptr);
    const auto* heal = dynamic_cast<const heal_actor*>(use->get_actor_ptr());
    REQUIRE(heal != nullptr);
    json.start_object();
    json.member("medium_battery_cell.capacity", battery->magazine->capacity);
    json.member("bandages.charges", bandages->charges_default());
    json.member("bandages.use_action.bandages_power", heal->bandages_power);
    json.member("bandages.use_action.move_cost", heal->move_cost);
    for (const auto* name : {"bat", "cudgel", "2h_flail_wood"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        const auto weapon = item::spawn(id);
        REQUIRE(weapon->count() == 1);
        json.member(id.str() + ".bashing", id->melee[DT_BASH]);
        json.member(id.str() + ".attack_cost", weapon->attack_cost());
        json.member(id.str() + ".reach", weapon->reach_range(get_avatar()));
        json.member(id.str() + ".weight_mg", units::to_milligram(weapon->weight()));
        json.member(id.str() + ".always_two_handed",
                    static_cast<int>(weapon->has_flag(flag_ALWAYS_TWOHAND)));
    }
    for (const auto* name : {"jacket_leather", "kevlar"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        REQUIRE(id->armor.get() != nullptr);
        json.member(id.str() + ".material_thickness", id->armor->thickness);
        const auto armor = item::spawn(id);
        for (const auto& part : hit_parts()) {
            json.member(id.str() + ".coverage." + part.id().str(), armor->get_coverage(part));
        }
    }
    json.end_object();
}

/// Sample inherited BN definitions after loading. Some ids are interned, so compare
/// flag and technique names in lexical order regardless of their registration order.
auto write_item_definitions(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    const auto names = [](const auto& ids) {
        namespace ranges = std::ranges;
        using namespace std::views;
        return ids | transform([](const auto& id) { return id.str(); })
             | ranges::to<std::set<std::string>>();
    };
    json.start_object();
    for (const auto* name :
         {"bat_metal_bolted", "battleaxe_fake", "bullwhip_razor", "DEBUG_hammer", "bat_nerf",
          "disinrag", "cable_instrument", "digital_urbex_map"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        const auto prefix = id.str() + ".";
        json.member(prefix + "symbol", id->sym);
        json.member(prefix + "weight_mg", units::to_milligram(id->weight));
        json.member(prefix + "volume_ml", units::to_milliliter(id->volume));
        json.member(prefix + "bashing", id->melee[DT_BASH]);
        json.member(prefix + "cutting", id->melee[DT_CUT]);
        json.member(prefix + "to_hit", id->m_to_hit);
        json.member(prefix + "flags", names(id->item_tags));
        json.member(prefix + "techniques", names(id->techniques));
        if (id->melee[DT_BASH] > 0) {
            const auto weapon = item::spawn(id);
            REQUIRE(weapon->count() == 1);
            json.member(prefix + "attack_cost", weapon->attack_cost());
            json.member(prefix + "reach", weapon->reach_range(get_avatar()));
        }
    }
    json.end_object();
}

struct survivor_sample {
    int stamina;
    int strength = 8;
    int dexterity = 8;
    int melee = 0;
};

/// Measure unburdened walks and one turn of recovery, then vary the avatar and
/// worn armor to exercise BN's low stamina penalty and optional two-handed grip.
auto write_survivor(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    clear_character(you, false);
    const auto maximum = you.get_stamina_max();
    json.start_object();
    json.member("maximum", maximum);
    you.set_stamina(0);
    you.update_stamina(1);
    json.member("regen", you.get_stamina());
    you.set_stamina(maximum);
    you.burn_move_stamina(100);
    json.member("walk_burn", maximum - you.get_stamina());
    you.set_stamina(maximum / 8);
    you.burn_move_stamina(141);
    json.member("walk_tired", maximum / 8 - you.get_stamina());

    const auto samples = std::array{
        survivor_sample{.stamina = maximum},
        survivor_sample{.stamina = maximum / 4},
        survivor_sample{.stamina = maximum / 8},
        survivor_sample{.stamina = 0},
        survivor_sample{.stamina = maximum, .strength = 2},
        survivor_sample{.stamina = maximum, .dexterity = 14},
        survivor_sample{.stamina = maximum, .melee = 10},
        survivor_sample{.stamina = maximum, .dexterity = 20, .melee = 10}};
    const auto melee = skill_id("melee");
    for (const auto* armor_id : {"none", "jacket_leather", "kevlar"}) {
        const auto armor = std::string(armor_id);
        CAPTURE(armor);
        clear_character(you, false);
        if (armor != "none") {
            REQUIRE_FALSE(you.wear_item(item::spawn(itype_id(armor)), false));
            for (const auto& part : {body_part_torso, body_part_arm_l, body_part_arm_r}) {
                json.member(armor + ".encumbrance." + part.str(), you.encumb(part));
            }
        }
        REQUIRE(you.primary_weapon().is_null());
        REQUIRE(you.has_two_arms());
        for (const auto& sample : samples) {
            you.set_str_bonus(sample.strength - you.str_max);
            you.set_dex_bonus(sample.dexterity - you.dex_max);
            you.set_skill_level(melee, sample.melee);
            you.set_stamina(sample.stamina);
            const auto prefix = string_format(
                "%d/%d/%d/%d.%s.", you.get_str(), you.get_dex(), you.get_skill_level(melee),
                you.get_stamina(), armor);
            const auto write_attack = [&](const item& weapon) {
                const auto key = prefix + (weapon.is_null() ? "unarmed" : weapon.typeId().str());
                json.member(key + ".moves", you.attack_cost(weapon));
                // Same-z melee attacks spend at least 50 stamina, even at high skill.
                json.member(key + ".stamina", std::max(50, you.get_melee_stamina_cost(weapon)));
            };
            write_attack(you.primary_weapon());
            for (const auto* name : {"bat", "cudgel", "2h_flail_wood"}) {
                write_attack(*item::spawn(itype_id(name)));
            }
        }
    }
    json.end_object();
}

/// Compare actual walking and running costs for a healthy, unburdened avatar. Short
/// steps exercise the configured floor, and diagonals exercise both rounding stages.
auto write_movement(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    clear_map();
    const auto cleanup = on_out_of_scope([]() { sounds::reset_sounds(); });
    auto& you = get_avatar();
    clear_character(you, false);
    const auto maximum = you.get_stamina_max();
    const auto threshold = maximum / 10;
    json.start_object();
    json.member("minimum", get_option<int>("MIN_MOVE_COST"));
    for (const auto stamina : {0, threshold - 1, threshold, threshold + 1, maximum}) {
        you.set_stamina(stamina);
        json.member("can_run." + std::to_string(stamina), static_cast<int>(you.can_run()));
    }
    for (const auto mode : {CMM_WALK, CMM_RUN}) {
        you.set_stamina(maximum);
        you.set_movement_mode(mode);
        REQUIRE(you.movement_mode_is(mode));
        const auto pace = mode == CMM_RUN ? "run" : "walk";
        for (const auto diagonal : {false, true}) {
            const auto costs =
                diagonal ? std::array{35, 142, 177, 284} : std::array{25, 100, 125, 200};
            for (const auto base : costs) {
                const auto prefix =
                    string_format("%s.%s.%d.", pace, diagonal ? "diag" : "axis", base);
                const auto moves = you.run_cost(base, diagonal);
                json.member(prefix + "moves", moves);
                for (const auto stamina : {maximum, maximum / 8}) {
                    you.set_stamina(stamina);
                    you.burn_move_stamina(moves);
                    json.member(prefix + std::to_string(stamina), stamina - you.get_stamina());
                }
            }
        }
    }

    // Two running steps use one turn. The second step leaves exactly 10% or one
    // point more before recovery, so on_move_effects must decide the pace first.
    auto& here = get_map();
    const auto origin = tripoint_bub_ms(60, 60, 0);
    const auto east = origin + tripoint_rel_ms::east();
    for (const auto& pos : {origin, east}) {
        here.ter_set(pos, ter_id("t_floor"));
        here.furn_set(pos, furn_id("f_null"));
    }
    for (const auto start : {threshold + 116, threshold + 117}) {
        clear_character(you, false);
        you.setpos(origin);
        you.set_stamina(start);
        you.set_moves(100);
        you.toggle_run_mode();
        REQUIRE(you.movement_mode_is(CMM_RUN));
        REQUIRE(g->walk_move(east));
        REQUIRE(g->walk_move(origin));
        REQUIRE(you.bub_pos() == origin);
        const auto prefix = "round_trip." + std::to_string(start) + ".";
        json.member(prefix + "moves", 100 - you.moves);
        you.update_stamina(1);
        json.member(prefix + "stamina", you.get_stamina());
        json.member(prefix + "running", static_cast<int>(you.movement_mode_is(CMM_RUN)));
    }
    json.end_object();
}

/// Read finalized base types before any spawned monster receives individual modifiers.
auto write_zombies(JsonOut& json) -> void {
    json.start_object();
    for (const auto* name : {"mon_zombie", "mon_zombie_rot", "mon_zombie_tough"}) {
        CAPTURE(name);
        const auto id = mtype_id(name);
        REQUIRE(id.is_valid());
        const auto& zombie = id.obj();
        json.member(name);
        json.start_object();
        json.member("hp", zombie.hp);
        json.member("speed", zombie.speed);
        json.member("vision_night", zombie.vision_night);
        json.member("melee_dice", zombie.melee_dice);
        json.member("melee_dice_sides", zombie.melee_sides);
        json.member("attack_cost", zombie.attack_cost);
        json.end_object();
    }
    json.end_object();
}

/// Exclude the null entry and Catch-only data the Rust catalog never sees.
auto reference_mtype(const mtype& type) -> bool {
    return type.id && (type.src.empty() || type.src.back().second != mod_id("test_data"));
}

/// A revival flag can draw a random special variant. Keep that draw
/// independent of the samples used to compare each monster's attitude.
auto corpse_lifetime(const mtype_id& id) -> int {
    const auto scope = rng_scope(42U);
    const auto body = item::make_corpse(id, calendar::turn);
    return to_turns<int>(body->get_shelf_life());
}

/// Compare finalized types including species flags. A fresh monster's destination
/// is its own square, which matters for KEEP_DISTANCE. Do not run a movement turn.
auto write_monster_definitions(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto scope = rng_scope(42U);
    REQUIRE(get_option<int>("MONSTER_RESILIENCE") == 100);
    const auto& you = get_avatar();
    const auto player_faction = mfaction_id("player");
    const auto origin = tripoint_bub_ms(60, 60, 0);
    auto types = MonsterGenerator::generator().get_all_mtypes() | filter(reference_mtype);
    // Native saves write individual flags by number, including unused slots.
    json.member(
        "monster_flag_names",
        all_enum_values<m_flag>() | transform(io::enum_to_string<m_flag>)
            | ranges::to<std::vector>());
    json.member("monster_definitions");
    json.start_object();
    for (const auto& type : types) {
        const auto sample = monster(type.id, origin);
        const auto flags =
            all_enum_values<m_flag>() | filter([&](const auto flag) { return type.has_flag(flag); })
            | transform([](const auto flag) { return io::enum_to_string(flag); })
            | ranges::to<std::set<std::string>>();
        const auto species =
            type.species | transform([](const auto& id) { return id.str(); })
            | ranges::to<std::set<std::string>>();
        json.member(type.id.str());
        json.start_object();
        json.member("symbol", type.sym);
        json.member("hp", type.hp);
        json.member("speed", type.speed);
        json.member("vision_night", type.vision_night);
        json.member("melee_dice", type.melee_dice);
        json.member("melee_dice_sides", type.melee_sides);
        json.member("attack_cost", type.attack_cost);
        json.member("aggression", type.agro);
        json.member("morale", type.morale);
        json.member("aggro_character", type.aggro_character);
        json.member("tracking_distance", type.tracking_distance);
        json.member("default_faction", type.default_faction.id().str());
        json.member("species", species);
        json.member("corpse_shelf_seconds", corpse_lifetime(type.id));
        json.member("flags", flags);
        json.member("player_relation",
                    io::enum_to_string(type.default_faction.obj().attitude(player_faction)));
        json.member("attitude", io::enum_to_string(sample.attitude(&you)));
        json.end_object();
    }
    json.end_object();
}

/// Sample named groups across parent and child types. Anonymous item groups
/// have process-local names, so their ids cannot be compared across engines.
auto write_monster_drops(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto scope = rng_scope(42U);
    const auto item_rate = override_option("ITEM_SPAWNRATE", "1");
    const auto clothing_rate = override_option("SPAWN_RATE_clothing", "1");
    json.start_object();
    for (const auto* name :
         {"mon_zombie", "mon_zombie_prisoner", "mon_dog", "mon_dog_pup", "mon_rabbit"}) {
        CAPTURE(name);
        const auto id = mtype_id(name);
        REQUIRE(id.is_valid());
        const auto& groups = id->death_drops;
        REQUIRE(groups.size() <= 1);
        json.member(name);
        if (groups.empty()) {
            json.write_null();
        } else {
            json.write(groups.front().str());
        }
    }
    // Compare only the two guaranteed pieces. The optional rolls use different RNGs.
    const auto origin = tripoint_bub_ms(60, 60, 0);
    auto& here = get_map();
    here.ter_set(origin, ter_id("t_floor"));
    here.furn_set(origin, furn_id("f_null"));
    here.i_clear(origin);
    auto prisoner = monster(mtype_id("mon_zombie_prisoner"), origin);
    prisoner.drop_items_on_death();
    const auto drops = here.i_at(origin) | transform([](const auto* it) { return it->typeId(); });
    for (const auto* name : {"striped_shirt", "striped_pants"}) {
        CAPTURE(name);
        const auto count = ranges::count(drops, itype_id(name));
        REQUIRE(count == 1);
        json.member(name, count);
    }
    here.i_clear(origin);
    json.end_object();
}

/// Export only concrete base-game entries. Catch also loads a separate test_data mod.
auto write_layer(JsonOut& json, const auto& definitions) -> void {
    json.start_object();
    for (const auto& entry : definitions) {
        if (!entry.id || (!entry.src.empty() && entry.src.back().second == mod_id("test_data"))) {
            continue;
        }
        auto symbol = entry.symbol();
        if (symbol == LINE_OXOX) { symbol = LINE_OXOX_UNICODE; }
        if (symbol == LINE_XOXO) { symbol = LINE_XOXO_UNICODE; }
        json.member(entry.id.str());
        json.start_object();
        json.member("cost", entry.movecost);
        json.member("symbol", symbol);
        json.member("open", entry.open.str());
        json.member("close", entry.close.str());
        json.member("flags", entry.get_flags());
        json.end_object();
    }
    json.end_object();
}

/// Cover every octant and a zero-length ray with the default initial slope.
auto write_lines(JsonOut& json) -> void {
    const auto center = point(24, 24);
    json.start_array();
    for (auto y = 0; y <= 48; ++y) {
        for (auto x = 0; x <= 48; ++x) {
            const auto target = point(x, y);
            json.start_object();
            json.member("from", center);
            json.member("to", target);
            json.member("path", line_to(center, target));
            json.end_object();
        }
    }
    json.end_array();
}

struct square {
    std::string terrain;
    std::string furniture = "f_null";
};

/// Seed one item directly on each square so even a sealed container can hold loot.
/// Test pickup through the same nearby search as the player, separately from walking and dropping.
auto write_item_access(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    clear_map();
    auto& here = get_map();
    const auto origin = tripoint_bub_ms(60, 60, 0);
    const auto east = origin + tripoint_rel_ms::east();
    get_avatar().setpos(origin);
    const auto samples = std::array{
        square{.terrain = "t_floor"},
        square{.terrain = "t_floor", .furniture = "f_rack"},
        square{.terrain = "t_floor", .furniture = "f_locker"},
        square{.terrain = "t_floor", .furniture = "f_safe_l"},
        square{.terrain = "t_floor", .furniture = "f_crate_c"},
        square{.terrain = "t_console_broken"}};
    json.start_object();
    for (const auto& tile : samples) {
        CAPTURE(tile.terrain, tile.furniture);
        here.ter_set(east, ter_id(tile.terrain));
        here.furn_set(east, furn_id(tile.furniture));
        here.add_item(east, item::spawn("bat"));
        REQUIRE(here.i_at(east).size() == 1);
        const auto prefix = tile.terrain + "." + tile.furniture + ".";
        json.member(prefix + "walk", here.passable_ter_furn(east));
        json.member(prefix + "pickup", pickup::nearby_items_for_pickup(origin).has_ground_items);
        json.member(prefix + "drop", here.can_put_items(east));
        here.i_clear(east);
    }
    json.end_object();
}

/// Measure a carried battery with worn storage and an occupied hand, then separately
/// drop each item. Only inventory drops pay the volume-dependent handling cost.
auto write_carry(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    const auto tokens = restore_on_out_of_scope(drop_token::get_provider());
    clear_map();
    auto& here = get_map();
    auto& you = get_avatar();
    clear_character(you, false);
    const auto origin = tripoint_bub_ms(60, 60, 0);
    const auto east = origin + tripoint_rel_ms::east();
    you.setpos(origin);
    here.ter_set(east, ter_id("t_floor"));
    json.start_object();
    for (const auto* name : {"bandages", "bandages_makeshift"}) {
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        json.member(id.str() + ".stack_size", id->stack_size);
        for (const auto count : {1, 2, 3, 6, 9}) {
            const auto pack = item::spawn(id, calendar::turn, count);
            REQUIRE(pack->count() == count);
            const auto prefix = id.str() + "." + std::to_string(count) + ".";
            json.member(prefix + "weight_mg", units::to_milligram(pack->weight()));
            json.member(prefix + "volume_ml", units::to_milliliter(pack->volume()));
        }
    }
    json.member("empty.storage_ml", units::to_milliliter(you.volume_capacity()));
    REQUIRE_FALSE(you.wear_item(item::spawn("jacket_leather"), false));
    REQUIRE_FALSE(you.wield(item::spawn("bat_metal_bolted")));
    here.add_item(east, item::spawn("medium_battery_cell"));
    auto stack = here.i_at(east);
    REQUIRE(stack.size() == 1);
    auto& battery = **stack.begin();
    REQUIRE(battery.ammo_remaining() == 0);
    auto targets = std::vector<pickup::pick_drop_selection>{
        {.target = &battery, .quantity = std::nullopt, .children = {}}};
    you.set_moves(1000);
    REQUIRE(pickup::do_pickup(targets, false));
    REQUIRE(here.i_at(east).empty());
    json.member("pickup.moves", 1000 - you.get_moves());
    json.member("equipped.weight_mg", units::to_milligram(you.weight_carried()));
    json.member("equipped.volume_ml", units::to_milliliter(you.volume_carried()));
    json.member("equipped.storage_ml", units::to_milliliter(you.volume_capacity()));
    json.member("spare_bat", you.can_pick_volume(you.primary_weapon()));
    json.member("spare_battery", you.can_pick_volume(battery));
    const auto drop = [&](const std::string& name, item& it, const int count) {
        you.set_moves(1000);
        you.drop(drop_locations{drop_location(it, count)}, east);
        REQUIRE(you.activity);
        you.activity->do_turn(you);
        REQUIRE(here.i_at(east).size() == 1);
        json.member("drop." + name + ".moves", 1000 - you.get_moves());
        here.i_clear(east);
    };
    drop("battery", battery, 1);
    auto& bandages = you.i_add(item::spawn("bandages"));
    REQUIRE(bandages.count() == 3);
    drop("bandage", bandages, 1);
    json.member("bandages.left", bandages.count());
    drop("remaining", bandages, 2);
    drop("wielded", you.primary_weapon(), 1);
    REQUIRE(you.worn.size() == 1);
    drop("worn", *you.worn.front(), 1);
    REQUIRE(you.weight_carried() == 0_gram);
    json.end_object();
}

/// Fill a rigid bottle and a flexible IV bag one charge at a time. Ask BN itself
/// how much more water fits, including whether it would mix in untreated water.
auto write_containers(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    const auto clean = item::spawn("water_clean", calendar::turn, 1);
    const auto untreated = item::spawn("water", calendar::turn, 1);
    json.start_object();
    json.member("water_clean.liquid", clean->made_of(LIQUID));
    json.member("water.liquid", untreated->made_of(LIQUID));
    for (const auto* name : {"bottle_plastic", "bag_iv"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        REQUIRE(id->container.get() != nullptr);
        auto vessel = item::spawn(id);
        REQUIRE(vessel->is_container_empty());
        const auto prefix = id.str() + ".";
        json.member(prefix + "capacity_ml", units::to_milliliter(vessel->get_container_capacity()));
        json.member(prefix + "rigid", id->rigid);
        json.member(prefix + "seals", id->container->seals);
        json.member(prefix + "watertight", id->container->watertight);
        for (const auto charges : {0, 1, 2}) {
            CAPTURE(charges);
            if (charges > 0) { REQUIRE_FALSE(vessel->fill_with(item::spawn(*clean))); }
            const auto sample = prefix + std::to_string(charges) + ".";
            json.member(sample + "weight_mg", units::to_milligram(vessel->weight()));
            json.member(sample + "volume_ml", units::to_milliliter(vessel->volume()));
            json.member(sample + "clean", vessel->get_remaining_capacity_for_liquid(*clean));
            json.member(sample + "untreated", vessel->get_remaining_capacity_for_liquid(*untreated));
        }
    }

    // Two charges fit the bag on the ground, but the carried bottle still
    // takes up its full volume when emptied. Check space for a pour both ways.
    auto& you = get_avatar();
    clear_character(you, false);
    REQUIRE_FALSE(you.wear_item(item::spawn("jacket_leather"), false));
    auto& bottle = you.i_add(item::spawn("bottle_plastic"));
    REQUIRE_FALSE(bottle.fill_with(item::spawn("water_clean", calendar::turn, 2)));
    auto& bag = you.i_add(item::spawn("bag_iv"));
    for (const auto charges : {0, 1}) {
        if (charges == 1) { REQUIRE_FALSE(you.pour_into(bag, bottle.contents.front().split(1))); }
        const auto sample = "jacket." + std::to_string(charges) + ".";
        json.member(sample + "weight_mg", units::to_milligram(you.weight_carried()));
        json.member(sample + "volume_ml", units::to_milliliter(you.volume_carried()));
        json.member(sample + "into_bag", bag.get_remaining_capacity_for_liquid(*clean, you) > 0);
        json.member(sample + "into_bottle",
                    bottle.get_remaining_capacity_for_liquid(*clean, you) > 0);
    }
    json.end_object();
}

/// Read every base-game battery magazine after inheritance. Use BN's ammo API on
/// carried cells to measure the actual transfer when a request exceeds either limit.
auto write_batteries(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto scope = rng_scope(42U);
    const auto battery = [](const auto* type) {
        return type->magazine && type->magazine->type.contains(ammotype("battery"))
            && (type->src.empty() || type->src.back().second != mod_id("test_data"));
    };
    const auto ids =
        item_controller->all() | filter(battery)
        | transform([](const auto* type) { return type->get_id().str(); })
        | ranges::to<std::set<std::string>>();
    json.start_object();
    for (const auto& id : ids) {
        const auto cell = item::spawn(itype_id(id));
        json.member(id + ".capacity", cell->ammo_capacity());
        json.member(id + ".initial", cell->ammo_remaining());
        json.member(id + ".rechargeable", cell->has_flag(flag_RECHARGE));
    }

    auto& you = get_avatar();
    clear_character(you, false);
    auto& spare = you.i_add(item::spawn("light_battery_cell"));
    auto& light = you.i_add(item::spawn("light_battery_cell"));
    auto& disposable = you.i_add(item::spawn("light_disposable_cell"));
    auto& medium = you.i_add(item::spawn("medium_battery_cell"));
    REQUIRE(&spare != &light);
    const auto measure = [&](const std::string& name, const item& cell) {
        json.member(name + ".weight_mg", units::to_milligram(cell.weight()));
        json.member(name + ".volume_ml", units::to_milliliter(cell.volume()));
    };
    const auto change = [&](const std::string& name, item& cell, const int amount) {
        if (amount > 0) {
            REQUIRE(cell.has_flag(flag_RECHARGE));
            const auto before = cell.ammo_remaining();
            cell.ammo_set(itype_id("battery"), before + amount);
            json.member(name + ".added", cell.ammo_remaining() - before);
        } else {
            json.member(name + ".used", cell.ammo_consume(-amount, you.bub_pos()));
        }
        json.member(name + ".remaining", cell.ammo_remaining());
        json.member(name + ".carried", you.has_item(cell));
        measure(name, cell);
    };
    measure("light.fresh", light);
    measure("disposable.fresh", disposable);
    measure("medium.fresh", medium);
    change("light.full", light, 100);
    change("light.partial", light, -40);
    json.member("light.spare", spare.ammo_remaining());
    change("disposable.empty", disposable, -300);
    change("medium.partial", medium, 75);
    change("medium.overfill", medium, 500);
    change("medium.overdraw", medium, -600);
    json.end_object();
}

/// Damage one of two identical weapons. At the limit, force BN's normal melee
/// wear path to apply one more increment and detach the broken weapon.
auto write_weapon_damage(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    json.start_object();
    for (const auto* name :
         {"bat", "bat_metal_bolted", "cudgel", "2h_flail_wood", "2h_flail_steel", "battleaxe_fake",
          "test_crt_club_zero", "test_crt_club_short", "test_crt_club_long"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        clear_character(you, false);
        REQUIRE_FALSE(you.wield(item::spawn(id)));
        auto& weapon = you.primary_weapon();
        auto& spare = you.i_add(item::spawn(id));
        REQUIRE(&weapon != &spare);
        const auto prefix = id.str() + ".";
        const auto limit = weapon.max_damage() / itype::damage_scale;
        json.member(prefix + "max_damage", limit);
        json.member(prefix + "chip_resistance", weapon.chip_resistance());
        for (auto hits = 0; hits <= limit; ++hits) {
            const auto sample = prefix + std::to_string(hits) + ".";
            json.member(sample + "damage", weapon.damage() / itype::damage_scale);
            json.member(sample + "level", weapon.damage_level(4));
            json.member(sample + "bashing", weapon.damage_melee(DT_BASH));
            // A large wear multiplier brings the one-in-N denominator to zero.
            const auto destroyed =
                hits == limit
                    ? you.handle_melee_wear(weapon, std::numeric_limits<float>::max())
                    : weapon.inc_damage();
            json.member(sample + "destroyed", destroyed);
            if (destroyed) { break; }
        }
        json.member(prefix + "armed", you.is_armed());
        json.member(prefix + "spare.carried", you.has_item(spare));
        json.member(prefix + "spare.damage", spare.damage() / itype::damage_scale);
    }
    json.end_object();
}

/// Compare the avatar's free hands before wearing a shield, after BN chooses
/// a side, and after a swap. A single fencing glove makes the choice observable.
auto write_hand_armor(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    const auto battery = item::spawn("medium_battery_cell");
    const auto plate = item::spawn("steel_plate");
    const auto bat = item::spawn("bat");
    const auto parts =
        std::array{body_part_arm_l, body_part_arm_r, body_part_hand_l, body_part_hand_r};
    const auto coverage = [&](const std::string& key, const item& armor) {
        for (const auto& part : parts) {
            // get_coverage alone reads the unsided template, even on the opposite arm.
            json.member(key + ".coverage." + part.str(),
                        armor.covers(part) ? armor.get_coverage(part) : 0);
        }
    };
    const auto measure = [&](const std::string& key) {
        for (const auto& part : parts) {
            json.member(key + ".encumbrance." + part.str(), you.encumb(part));
        }
        json.member(key + ".battery.handling", you.item_handling_cost(*battery));
        json.member(key + ".plate.handling", you.item_handling_cost(*plate));
        json.member(key + ".plate.wield", you.can_wield(*plate).success());
        json.member(key + ".bat.wield", you.can_wield(*bat).success());
        for (const auto* weapon : {&you.primary_weapon(), bat.get()}) {
            const auto prefix = key + (weapon->is_null() ? ".unarmed" : ".bat");
            json.member(prefix + ".moves", you.attack_cost(*weapon));
            json.member(prefix + ".stamina", std::max(50, you.get_melee_stamina_cost(*weapon)));
        }
    };
    const auto measure_shield = [&](const std::string& key, const itype_id& id) {
        auto shield = item::spawn(id);
        auto& worn = *shield;
        REQUIRE_FALSE(you.wear_item(std::move(shield), false));
        for (const auto swap : {false, true}) {
            if (swap) {
                const auto before = you.get_moves();
                REQUIRE(you.change_side(worn, false));
                json.member(key + ".swap.moves", before - you.get_moves());
            }
            REQUIRE(worn.get_side() != side::BOTH);
            const auto prefix = key + (swap ? ".swapped" : ".auto");
            json.member(prefix + ".left", worn.get_side() == side::LEFT);
            coverage(prefix, worn);
            measure(prefix);
        }
    };
    json.start_object();
    for (const auto* name :
         {"none", "gloves_leather", "gauntlet_fencing", "gauntlet_fencing_l", "jacket_gloves"}) {
        CAPTURE(name);
        const auto key = std::string(name);
        clear_character(you, false);
        REQUIRE_FALSE(battery->is_two_handed(you));
        REQUIRE(plate->is_two_handed(you));
        if (key == "jacket_gloves") {
            REQUIRE_FALSE(you.wear_item(item::spawn("jacket_leather"), false));
        }
        if (key != "none") {
            const auto id = itype_id(key == "jacket_gloves" ? "gloves_leather" : name);
            auto gloves = item::spawn(id);
            const auto& worn = *gloves;
            REQUIRE_FALSE(you.wear_item(std::move(gloves), false));
            if (key != "jacket_gloves") {
                json.member(key + ".thickness", id->armor->thickness);
                coverage(key, worn);
            }
        }
        measure(key + ".none");
        measure_shield(key, itype_id("shield_wooden"));
    }
    clear_character(you, false);
    measure_shield("targe", itype_id("shield_targe_wooden"));
    for (const auto* name : {"shield_wooden", "shield_targe_wooden"}) {
        const auto id = itype_id(name);
        const auto shield = item::spawn(id);
        json.member(id.str() + ".thickness", id->armor->thickness);
        for (const auto* weapon : {"bat", "steel_plate"}) {
            clear_character(you, false);
            REQUIRE_FALSE(you.wield(item::spawn(itype_id(weapon))));
            json.member(id.str() + ".wear_with." + weapon, you.can_wear(*shield).success());
        }
    }
    json.end_object();
}

/// Each platinum bit weighs one gram. Sample the first whole percent of overburden
/// and the first speed penalty on either side of their integer rounding boundaries.
auto write_burden(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    clear_character(you, false);
    json.start_object();
    for (const auto strength : {1, 8, 20}) {
        you.set_str_bonus(strength - you.str_max);
        json.member("capacity_mg." + std::to_string(strength),
                    units::to_milligram(you.weight_capacity()));
    }
    you.set_str_bonus(0);
    for (const auto grams : {44999, 45000, 45001, 180000, 180001}) {
        const auto prefix = std::to_string(grams) + ".";
        json.member(prefix + "safe", you.can_pick_weight(grams * 1_gram, true));
        json.member(prefix + "dangerous", you.can_pick_weight(grams * 1_gram, false));
    }
    for (const auto grams : {44999, 45000, 45001, 45449, 45450, 46799, 46800, 67500, 180000}) {
        CAPTURE(grams);
        clear_character(you, false);
        you.i_add(item::spawn("test_platinum_bit", calendar::turn, grams));
        REQUIRE(you.weight_carried() == grams * 1_gram);
        const auto prefix = std::to_string(grams) + ".";
        for (const auto mode : {CMM_WALK, CMM_RUN}) {
            const auto maximum = you.get_stamina_max();
            you.set_stamina(maximum);
            you.set_movement_mode(mode);
            REQUIRE(you.movement_mode_is(mode));
            const auto moves = you.run_cost(100, false);
            you.burn_move_stamina(moves);
            json.member(prefix + (mode == CMM_RUN ? "run" : "walk"), maximum - you.get_stamina());
        }
        // Recalculate at turn start before the separate inventory overflow check.
        you.reset();
        json.member(prefix + "speed", you.get_speed());
    }
    json.end_object();
}

/// Read the six independent pools, then hit each of the seven weighted targets.
/// Checking every pool also detects an eye hit that damages the head twice.
auto write_injury_damage(JsonOut& json, avatar& you) -> void {
    clear_character(you, false);
    const auto pools = you.get_all_body_parts(true);
    REQUIRE(pools.size() == 6);
    for (const auto strength : {1, 8, 20}) {
        you.str_max = strength;
        you.recalc_hp();
        for (const auto& pool : pools) {
            json.member(string_format("max.%d.%s", strength, pool.id().str()),
                        you.get_part_hp_max(pool));
        }
    }
    for (const auto& part : hit_parts()) {
        clear_character(you, false);
        you.recalc_hp();
        you.set_all_parts_hp_to_max();
        const auto main = Character::bp_to_hp(part.id());
        const auto prefix = "hit." + part.id().str() + ".";
        json.member(prefix + "main", main.str());
        json.member(prefix + "vital", main->essential);
        you.apply_damage(nullptr, part, 9);
        for (const auto& pool : pools) {
            json.member(prefix + pool.id().str(), you.get_part_hp_cur(pool));
        }
        you.set_part_hp_cur(main.id(), 0);
        json.member(prefix + "dead", you.is_dead_state());
    }
}

/// Character::suffer marks broken legs as disabled. Only sample a run if
/// the avatar can start it. Keep diagonal normalization inside run_cost.
auto write_injury_movement(JsonOut& json, avatar& you) -> void {
    struct wounds {
        int left = 0;
        int right = 0;
    };
    const auto samples = std::array{
        wounds{},
        wounds{.left = 1},
        wounds{.left = 18},
        wounds{.left = 23, .right = 11},
        wounds{.left = 42, .right = 42},
        wounds{.left = 84},
        wounds{.right = 84},
        wounds{.left = 84, .right = 84}};
    const auto left = bodypart_id("leg_l");
    const auto right = bodypart_id("leg_r");
    for (const auto sample : samples) {
        clear_character(you, false);
        you.recalc_hp();
        you.set_all_parts_hp_to_max();
        you.set_part_hp_cur(left, you.get_part_hp_max(left) - sample.left);
        you.set_part_hp_cur(right, you.get_part_hp_max(right) - sample.right);
        you.suffer();
        const auto prefix = string_format("legs.%d.%d.", sample.left, sample.right);
        json.member(prefix + "can_run", you.can_run());
        for (const auto mode : {CMM_WALK, CMM_RUN}) {
            if (mode == CMM_RUN && !you.can_run()) { continue; }
            you.set_movement_mode(mode);
            REQUIRE(you.movement_mode_is(mode));
            const auto pace = prefix + (mode == CMM_RUN ? "run." : "walk.");
            json.member(pace + "axis", you.run_cost(100));
            json.member(pace + "diag", you.run_cost(142, true));
        }
    }
}

/// Exercise real cut, stab and bullet damage around the bleeding thresholds.
/// Durations draw from a random stream, but intensity and its cap are fixed.
auto write_bleeding(JsonOut& json, avatar& you) -> void {
    const auto bleed = efftype_id("bleed");
    const auto arm = bodypart_str_id("arm_l");
    for (const auto type : {DT_BASH, DT_CUT, DT_STAB, DT_BULLET}) {
        for (const auto damage : {15, 16, 49, 50, 74, 75}) {
            clear_character(you, false);
            you.deal_damage(nullptr, arm.id(), damage_instance(type, damage));
            json.member(string_format("bleed.%s.%d", io::enum_to_string(type), damage),
                        you.get_effect_int(bleed, arm));
        }
    }
    clear_character(you, false);
    you.add_effect(bleed, 10_minutes, arm, 3);
    auto& wound = you.get_effect(bleed, arm);
    REQUIRE_FALSE(wound.is_null());
    json.member("bleed.maximum", wound.get_max_intensity());
    json.member("bleed.increment", wound.get_int_add_val());
    json.member("bleed.max_seconds", to_seconds<int>(wound.get_max_duration()));
    REQUIRE_FALSE(wound.decay(calendar::turn_zero + 120_seconds, false));
    json.member("bleed.after_tick", wound.get_intensity());
}

/// Finish the heal actor on an untrained survivor. Sample full duration
/// and both sides of an intensity boundary for each treatment site.
auto write_injury_treatment(JsonOut& json, avatar& you) -> void {
    const auto id = itype_id("bandages");
    const auto* use = id->get_use("heal");
    REQUIRE(use != nullptr);
    const auto* actor = dynamic_cast<const heal_actor*>(use->get_actor_ptr());
    REQUIRE(actor != nullptr);
    clear_character(you, false);
    json.member("bandage.level", actor->get_bandaged_level(you));
    json.member("bandage.moves", actor->move_cost);
    json.member("bandage.bleed", std::lround(100 * actor->bleed));
    json.member("bandage.bite", std::lround(100 * actor->bite));
    json.member("bandage.infect", std::lround(100 * actor->infect));
    const auto bandaged = efftype_id("bandaged");
    for (const auto& part : you.get_all_body_parts(true)) {
        clear_character(you, false);
        you.set_healthy(0);
        you.set_part_hp_cur(part, 40);
        auto pack = item::spawn(id);
        actor->finish_using(you, you, *pack, part.id());
        auto& applied = you.get_effect(bandaged, part.id());
        REQUIRE_FALSE(applied.is_null());
        const auto prefix = "bandage." + part.id().str() + ".";
        json.member(prefix + "immediate", you.get_part_hp_cur(part) - 40);
        json.member(prefix + "seconds", to_seconds<int>(applied.get_duration()));
        for (const auto remaining : {86400, 86399, 21600, 21599, 1}) {
            applied.set_duration(time_duration::from_seconds(remaining));
            const auto at = prefix + std::to_string(remaining) + ".";
            json.member(at + "intensity", applied.get_intensity());
            json.member(at + "rate_x100",
                        std::lround(you.healing_rate_medicine(0.0f, part) * 86400 * 100));
        }
    }
}

/// Keep injury scenarios separate from the healthy avatar used by legacy checks.
auto write_injuries(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    json.start_object();
    write_injury_damage(json, you);
    write_injury_movement(json, you);
    write_bleeding(json, you);
    write_injury_treatment(json, you);
    json.end_object();
}

/// Sample fresh monsters only. Looking up effective resistance clamps unused
/// negative armor defaults just like monster::absorb_hit does.
auto write_monster_combat(JsonOut& json) -> void {
    using namespace std::views;
    const auto scope = rng_scope(42U);
    const auto origin = tripoint_bub_ms(60, 60, 0);
    auto types = MonsterGenerator::generator().get_all_mtypes() | filter(reference_mtype);
    for (const auto& type : types) {
        const auto sample = monster(type.id, origin);
        const auto prefix = type.id.str() + ".";
        const auto armor = sample.resists();
        json.member(prefix + "melee_skill", static_cast<int>(sample.get_hit_base()));
        json.member(prefix + "dodge", static_cast<int>(sample.get_dodge_base()));
        json.member(prefix + "size_penalty", sample.size_melee_penalty());
        json.member(prefix + "can_bleed", !sample.is_immune_effect(efftype_id("bleed")));
        const auto reaction = [&](const auto& key, const auto defense) {
            json.member(prefix + key);
            if (type.sp_defense == defense) {
                json.write(type.def_chance);
            } else {
                json.write_null();
            }
        };
        reaction("zapback", &mdefense::zapback);
        reaction("acid_splash", &mdefense::acidsplash);
        for (const auto& [id, kind] : get_dt_map()) {
            const auto key = prefix + id + ".";
            const auto unit = damage_unit(kind, 1);
            json.member(key + "resist", static_cast<int>(armor.get_effective_resist(unit)));
            json.member(key + "immune", sample.is_immune_damage(kind));
            json.member(key + "amount", static_cast<int>(type.melee_damage.type_damage(kind)));
            json.member(key + "penetration",
                        static_cast<int>(type.melee_damage.get_armor_pen(kind)));
        }
    }
}

/// Compare actual worn-side coverage, per-material armor and damage scaling.
/// The fifth damage increment destroys a standard garment.
auto write_combat_armor(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto blocks_when_worn = [](const auto* type) -> bool {
        return type->has_flag(flag_BLOCK_WHILE_WORN)
            && (type->src.empty() || type->src.back().second != mod_id("test_data"));
    };
    auto names =
        item_controller->all() | filter(blocks_when_worn)
        | transform([](const auto* type) { return type->get_id().str(); })
        | ranges::to<std::set<std::string>>();
    names.insert(
        {"jacket_leather", "kevlar", "gloves_leather", "gauntlet_fencing", "gauntlet_fencing_l",
         "striped_shirt", "striped_pants", "hoodie", "hat_hard", "helmet_army",
         "ballistic_vest_light", "pants_leather"});
    for (const auto& name : names) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        auto armor = item::spawn(id);
        if (armor->is_sided()) { REQUIRE(armor->set_side(side::LEFT)); }
        const auto prefix = id.str() + ".";
        if (armor->has_flag(flag_BLOCK_WHILE_WORN)) {
            const auto bonus =
                armor->has_technique(matec_id("WBLOCK_3"))   ? 8
                : armor->has_technique(matec_id("WBLOCK_2")) ? 6
                : armor->has_technique(matec_id("WBLOCK_1"))
                    ? 4
                    : 2;
            json.member(prefix + "block_bonus", bonus);
            json.member(prefix + "block_chip", armor->chip_resistance());
            json.member(prefix + "block_coverage", armor->get_avg_coverage());
            json.member(prefix + "sided", armor->is_sided());
            json.member(prefix + "restricts_hands", armor->has_flag(flag_RESTRICT_HANDS));
        }
        json.member(prefix + "layer", static_cast<int>(armor->get_layer()));
        json.member(prefix + "conductive", armor->conductive());
        json.member(prefix + "parts", armor->get_covered_body_parts().count());
        json.member(prefix + "chip", armor->chip_resistance(!armor->has_flag(flag_STURDY)));
        json.member(prefix + "sturdy", armor->has_flag(flag_STURDY));
        json.member(prefix + "fragile", armor->has_flag(flag_FRAGILE));
        json.member(prefix + "unbreakable", armor->has_flag(flag_UNBREAKABLE));
        json.member(prefix + "max_damage", armor->max_damage() / itype::damage_scale);
        for (const auto& part : hit_parts()) {
            const auto coverage = armor->covers(part) ? armor->get_coverage(part) : 0;
            json.member(prefix + "coverage." + part.id().str(), coverage);
        }
        for (const auto& [key, kind] : get_dt_map()) {
            json.member(prefix + key + ".self", std::min(65535, armor->damage_resist(kind, true)));
        }
        for (const auto damage : {0, 1, 2, 3, 4}) {
            armor->set_damage(damage * itype::damage_scale);
            for (const auto& [key, kind] : get_dt_map()) {
                json.member(prefix + key + "." + std::to_string(damage), armor->damage_resist(kind));
            }
        }
    }
}

/// Carry penetration from the leather jacket into the vest beneath it.
auto write_penetration(JsonOut& json) -> void {
    const auto jacket = item::spawn("jacket_leather");
    const auto vest = item::spawn("kevlar");
    for (const auto kind : {DT_BASH, DT_CUT, DT_STAB, DT_BULLET}) {
        for (const auto penetration : {0, 3, 8, 20, 50}) {
            auto hit = damage_unit(kind, 40, penetration);
            const auto key = string_format("layers.%s.%d.", io::enum_to_string(kind), penetration);
            jacket->mitigate_damage(hit);
            json.member(key + "outer", static_cast<int>(hit.amount));
            json.member(key + "remaining", static_cast<int>(hit.res_pen));
            vest->mitigate_damage(hit);
            json.member(key + "inner", static_cast<int>(hit.amount));
            json.member(key + "spent", static_cast<int>(hit.res_pen));
        }
    }
}

/// Ask the melee system for its average roll, then apply Creature's per-type
/// truncation. The preview assumes no critical hit or target armor.
auto write_combat_preview(JsonOut& json) -> void {
    auto& you = get_avatar();
    clear_character(you, false);
    REQUIRE(you.primary_weapon().is_null());
    for (const auto strength : {1, 8, 20}) {
        you.set_str_bonus(strength - you.str_max);
        const auto preview = [&](const item& weapon) {
            auto damage = damage_instance{};
            melee::roll_all_damage(you, false, damage, true, weapon, melee::default_attack(weapon));
            const auto id = weapon.is_null() ? "unarmed" : weapon.typeId().str();
            const auto total =
                static_cast<int>(damage.type_damage(DT_BASH))
                + static_cast<int>(damage.type_damage(DT_CUT))
                + static_cast<int>(damage.type_damage(DT_STAB));
            json.member(string_format("preview.%d.%s", strength, id), total);
        };
        preview(you.primary_weapon());
        for (const auto* name :
             {"bat", "knife_combat", "katana", "spear_wood", "spear_steel", "katar",
              "glass_shiv"}) {
            preview(*item::spawn(itype_id(name)));
        }
    }
}

/// Item_factory finalizes STAB before the first swing. Test both damage
/// types on the same weapon at each wear level, including pure blades.
auto write_combat(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    json.start_object();
    write_monster_combat(json);
    write_combat_armor(json);
    write_penetration(json);
    write_combat_preview(json);
    for (const auto* name :
         {"knife_combat", "katana", "spear_wood", "spear_steel", "katar", "glass_shiv"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        auto weapon = item::spawn(id);
        json.member(id.str() + ".moves", weapon->attack_cost());
        json.member(id.str() + ".conductive", weapon->conductive());
        json.member(id.str() + ".chip", weapon->chip_resistance());
        for (const auto damage : {0, 1, 2, 3, 4}) {
            weapon->set_damage(damage * itype::damage_scale);
            const auto key = id.str() + "." + std::to_string(damage) + ".";
            json.member(key + "cut", weapon->damage_melee(DT_CUT));
            json.member(key + "stab", weapon->damage_melee(DT_STAB));
        }
    }
    json.end_object();
}

struct ranged_sample {
    const char* gun;
    const char* ammo;
};

/// Load actual rounds, including black powder, FMJ, multi-pellet shot,
/// arrows and bolts. Query the weapon after the magazine has been attached.
auto write_shots(JsonOut& json, avatar& you) -> void {
    const auto samples = std::array{
        ranged_sample{.gun = "glock_19", .ammo = "9mm"},
        ranged_sample{.gun = "glock_19", .ammo = "9mmfmj"},
        ranged_sample{.gun = "glock_19", .ammo = "9mmP"},
        ranged_sample{.gun = "glock_17", .ammo = "9mm"},
        ranged_sample{.gun = "ar15", .ammo = "223"},
        ranged_sample{.gun = "ar15", .ammo = "556"},
        ranged_sample{.gun = "sw_619", .ammo = "38_special"},
        ranged_sample{.gun = "remington_870", .ammo = "shot_00"},
        ranged_sample{.gun = "remington_870", .ammo = "bp_shot_00"},
        ranged_sample{.gun = "remington_870", .ammo = "shot_slug"},
        ranged_sample{.gun = "shortbow", .ammo = "arrow_wood"},
        ranged_sample{.gun = "longbow", .ammo = "arrow_wood"},
        ranged_sample{.gun = "shortbow", .ammo = "arrow_field_point_fletched"},
        ranged_sample{.gun = "longbow", .ammo = "arrow_fire_hardened_fletched"},
        ranged_sample{.gun = "crossbow", .ammo = "bolt_wood"}};
    for (const auto& sample : samples) {
        CAPTURE(sample.gun, sample.ammo);
        const auto id = itype_id(sample.gun);
        const auto round = itype_id(sample.ammo);
        REQUIRE(id.is_valid());
        REQUIRE(round.is_valid());
        auto gun = item::spawn(id);
        gun->ammo_set(round, 1);
        REQUIRE(gun->ammo_current() == round);
        const auto prefix = id.str() + "." + round.str() + ".";
        const auto& ammo = *round->ammo;
        json.member(prefix + "skill", gun->gun_skill().str());
        json.member(prefix + "ammo_type", ammo.type.str());
        json.member(prefix + "integral", gun->magazine_integral());
        json.member(prefix + "clip", id->gun->clip);
        json.member(prefix + "well", units::to_milliliter(id->magazine_well));
        json.member(prefix + "reload", id->gun->reload_time);
        json.member(prefix + "one", gun->has_flag(flag_RELOAD_ONE));
        json.member(prefix + "draw", gun->has_flag(flag_STR_DRAW));
        json.member(prefix + "ras", gun->has_flag(flag_RELOAD_AND_SHOOT));
        json.member(prefix + "min_strength", gun->get_min_str());
        json.member(prefix + "cost", ranged::time_to_attack(you, *gun, nullptr));
        json.member(prefix + "consumed", gun->ammo_required());
        json.member(prefix + "dispersion", gun->gun_dispersion());
        json.member(prefix + "sights", gun->sight_dispersion());
        json.member(prefix + "speed", gun->gun_speed());
        json.member(prefix + "recoil", gun->gun_recoil());
        json.member(prefix + "pellets", ammo.shot ? ammo.shot->count : 1);
        json.member(prefix + "angle", ammo.shot ? static_cast<int>(ammo.shot->half_angle) : 0);
        json.member(prefix + "recovery", ammo.dont_recover_one_in);
        for (const auto strength : {5, 6, 8, 10}) {
            you.set_str_bonus(strength - you.str_max);
            const auto key = prefix + std::to_string(strength) + ".";
            auto damage = gun->gun_damage();
            damage.mult_damage(ranged::str_draw_damage_modifier(*gun, you));
            json.member(key + "range", gun->gun_range(&you));
            for (const auto kind : {DT_BULLET, DT_STAB}) {
                const auto label = key + (kind == DT_STAB ? "stab." : "bullet.");
                json.member(label + "damage", static_cast<int>(damage.type_damage(kind)));
                json.member(label + "pen", static_cast<int>(damage.get_armor_pen(kind)));
                auto armor = resistances{};
                armor.set_resist(kind, 14.0f);
                auto after = 0;
                for (const auto& hit : damage) {
                    if (hit.type == kind) {
                        const auto reduced =
                            std::max(0.0f, hit.amount - armor.get_effective_resist(hit));
                        after += static_cast<int>(reduced * hit.damage_multiplier);
                    }
                }
                json.member(label + "armor14", after);
            }
        }
    }
}

/// An untrained avatar throws one physical object or one charge. Test both
/// ends of the mass curve, overrides on blades and a load too heavy to throw.
auto write_throws(JsonOut& json, avatar& you) -> void {
    for (const auto* name :
         {"grenade", "rock", "anvil", "bat", "knife_combat", "spear_wood", "spear_steel",
          "throwing_knife", "throwing_axe", "9mm", "arrow_wood"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        auto thrown = item::spawn(id, calendar::turn, 1);
        for (const auto strength : {1, 5, 8, 12, 20}) {
            you.set_str_bonus(strength - you.str_max);
            const auto key = string_format("throw.%s.%d.", name, strength);
            json.member(key + "range", you.throw_range(*thrown));
            const auto damage = ranged::throw_damage_projectile(*thrown, 0, strength).impact;
            json.member(key + "bash", static_cast<int>(damage.type_damage(DT_BASH)));
            json.member(key + "cut", static_cast<int>(damage.type_damage(DT_CUT)));
            json.member(key + "stab", static_cast<int>(damage.type_damage(DT_STAB)));
        }
    }
}

/// Follow the inert grenade's transform to the active item's explosion actor
/// so that a change in either the delay or the blast is visible to CRT.
auto write_explosives(JsonOut& json) -> void {
    for (const auto* name :
         {"grenade", "improvised_grenade", "improvised_pipebomb", "dynamite_bomb"}) {
        CAPTURE(name);
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        const auto* pin = id->get_use("transform");
        REQUIRE(pin != nullptr);
        const auto* armed = dynamic_cast<const iuse_transform*>(pin->get_actor_ptr());
        REQUIRE(armed != nullptr);
        const auto* action = armed->target->get_use("explosion");
        REQUIRE(action != nullptr);
        const auto* actor = dynamic_cast<const explosion_iuse*>(action->get_actor_ptr());
        REQUIRE(actor != nullptr);
        const auto& blast = actor->explosion;
        REQUIRE(blast.fragment.has_value());
        const auto& fragment = *blast.fragment;
        const auto prefix = id.str() + ".";
        json.member(prefix + "fuse", armed->ammo_qty);
        json.member(prefix + "damage", blast.damage);
        json.member(prefix + "radius", static_cast<int>(blast.radius));
        json.member(prefix + "fragment", static_cast<int>(fragment.impact.type_damage(DT_BULLET)));
        json.member(prefix + "range", fragment.range);
        json.member(prefix + "armor",
                    std::lround(fragment.impact.get_armor_mult(DT_BULLET) * 100.0f));
    }
}

struct magazine_sample {
    const char* gun;
    const char* magazine;
    const char* ammo;
};

/// Use actual inventory locations and insert and eject the same magazine.
/// Measure each step separately so obtaining the rounds cannot mask a wrong
/// reload cost or a magazine that protrudes from the well.
auto write_magazine_cycle(JsonOut& json, avatar& you, const magazine_sample& sample) -> void {
    CAPTURE(sample.gun, sample.magazine, sample.ammo);
    const auto mag_id = itype_id(sample.magazine);
    const auto ammo_id = itype_id(sample.ammo);
    const auto capacity = mag_id->magazine->capacity;
    for (const auto count : {0, 1, capacity}) {
        clear_character(you);
        you.set_str_bonus(8 - you.str_max);
        auto& gun = you.i_add(item::spawn(itype_id(sample.gun)));
        auto& mag = you.i_add(item::spawn(mag_id, calendar::turn, 0));
        auto& ammo = you.i_add(item::spawn(ammo_id, calendar::turn, capacity + 1));
        const auto key = string_format("reload.%s.%d.", sample.magazine, count);
        const auto measure = [&](const std::string& label, const item& obj) {
            json.member(key + label + ".mg", units::to_milligram(obj.weight()));
            json.member(key + label + ".ml", units::to_milliliter(obj.volume()));
        };
        REQUIRE(gun.magazine_current() == nullptr);
        REQUIRE(mag.ammo_remaining() == 0);
        measure("bare", gun);
        if (count > 0) {
            auto fill = item_reload_option(&you, &mag, &mag, ammo);
            fill.qty(count);
            REQUIRE(fill.qty() == count);
            json.member(key + "obtain_rounds", ammo.obtain_cost(you, count));
            json.member(key + "fill", you.item_reload_cost(mag, ammo, count));
            json.member(key + "fill_total", fill.moves());
            REQUIRE(mag.reload(you, ammo, count));
        }
        REQUIRE(mag.ammo_remaining() == count);
        measure("mag", mag);
        const auto insert = item_reload_option(&you, &gun, &gun, mag);
        json.member(key + "obtain_mag", mag.obtain_cost(you, 1));
        json.member(key + "insert", you.item_reload_cost(gun, mag, 1));
        json.member(key + "insert_total", insert.moves());
        REQUIRE(gun.reload(you, mag, 1));
        REQUIRE(gun.magazine_current() == &mag);
        REQUIRE(gun.ammo_remaining() == count);
        measure("loaded", gun);
        if (count == 0) {
            const auto top_off = item_reload_option(&you, &mag, &gun, ammo);
            REQUIRE(top_off.qty() == capacity);
            json.member(key + "top_off", top_off.moves());
        }
        you.set_moves(1000);
        REQUIRE(avatar_funcs::unload_item(you, gun));
        json.member(key + "eject", 1000 - you.get_moves());
        REQUIRE(gun.magazine_current() == nullptr);
        if (count > 0) {
            you.set_moves(1000);
            REQUIRE(avatar_funcs::unload_item(you, mag));
            json.member(key + "empty", 1000 - you.get_moves());
            REQUIRE(mag.ammo_remaining() == 0);
        }
    }
}

/// Compare the extra time spent drawing a bow against an ordinary single
/// shell reload and a strength-assisted crossbow. No aiming moves are paid.
auto write_reload_costs(JsonOut& json, avatar& you) -> void {
    for (const auto& sample :
         {magazine_sample{.gun = "glock_19", .magazine = "glockmag", .ammo = "9mm"},
          magazine_sample{.gun = "glock_19", .magazine = "glockbigmag", .ammo = "9mm"},
          magazine_sample{.gun = "ar15", .magazine = "stanag30", .ammo = "223"}}) {
        write_magazine_cycle(json, you, sample);
    }
    for (const auto& sample :
         {ranged_sample{.gun = "shortbow", .ammo = "arrow_wood"},
          ranged_sample{.gun = "longbow", .ammo = "arrow_wood"},
          ranged_sample{.gun = "crossbow", .ammo = "bolt_wood"},
          ranged_sample{.gun = "remington_870", .ammo = "shot_00"},
          ranged_sample{.gun = "sw_619", .ammo = "38_special"}}) {
        clear_character(you);
        auto& gun = you.i_add(item::spawn(itype_id(sample.gun)));
        auto& ammo = you.i_add(item::spawn(itype_id(sample.ammo), calendar::turn, 10));
        for (const auto strength : {5, 8, 12, 20}) {
            you.set_str_bonus(strength - you.str_max);
            const auto key = string_format("reload.%s.%d.", sample.gun, strength);
            const auto reload = item_reload_option(&you, &gun, &gun, ammo);
            REQUIRE(reload.qty() == 1);
            json.member(key + "obtain", ammo.obtain_cost(you, 1));
            json.member(key + "insert", you.item_reload_cost(gun, ammo, 1));
            json.member(key + "total", reload.moves());
        }
    }
}

/// A sling borrows the avatar's throwing range, while explosive rounds look
/// up the radius on a separate ammo_effect record.
auto write_ranged_effects(JsonOut& json, avatar& you) -> void {
    clear_character(you, false);
    for (const auto* name : {"pebble", "rock"}) {
        auto sling = item::spawn("sling");
        sling->ammo_set(itype_id(name), 1);
        REQUIRE(sling->ammo_remaining() == 1);
        for (const auto strength : {1, 5, 8, 12, 20}) {
            you.set_str_bonus(strength - you.str_max);
            json.member(string_format("sling.%s.%d.range", name, strength), sling->gun_range(&you));
        }
    }
    for (const auto* name : {"arrow_exploding", "bolt_explosive", "shot_he", "40x46mm_m433"}) {
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        const auto& effects = id->ammo->ammo_effects;
        const auto blast = std::ranges::find_if(effects, [](const auto& effect) {
            return effect->aoe_explosion_data.damage > 0;
        });
        REQUIRE(blast != effects.end());
        const auto& data = (*blast)->aoe_explosion_data;
        json.member(id.str() + ".damage", data.damage);
        json.member(id.str() + ".radius", static_cast<int>(data.radius));
    }
}

/// Verify magazine fit with the actual loaded item and keep battery cells
/// separate from magazines used as a source of rounds.
auto write_ranged(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    auto& you = get_avatar();
    clear_character(you, false);
    json.start_object();
    for (const auto* name :
         {"glockmag", "glock17_17", "glockbigmag", "stanag30", "stanag5", "m9mag"}) {
        const auto id = itype_id(name);
        REQUIRE(id.is_valid());
        auto mag = item::spawn(id);
        const auto prefix = id.str() + ".";
        json.member(prefix + "capacity", mag->ammo_capacity());
        json.member(prefix + "reload", id->magazine->reload_time);
        for (const auto* gun_name : {"glock_19", "glock_17", "ar15", "remington_870", "shortbow"}) {
            auto gun = item::spawn(itype_id(gun_name));
            json.member(prefix + gun_name, gun->magazine_compatible().contains(id));
        }
    }
    write_shots(json, you);
    write_throws(json, you);
    write_explosives(json);
    write_ranged_effects(json, you);
    write_reload_costs(json, you);
    json.end_object();
}

/// Compare legal steps, including the passability check before combined_movecost.
auto write_steps(JsonOut& json) -> void {
    const auto samples = std::array{
        square{.terrain = "t_floor"},
        square{.terrain = "t_floor", .furniture = "f_bench"},
        square{.terrain = "t_water_sh"},
        square{.terrain = "t_floor", .furniture = "f_table"},
        square{.terrain = "t_door_o"},
        square{.terrain = "t_floor", .furniture = "f_crate_c"},
        square{.terrain = "t_wall", .furniture = "f_bench"}};
    auto& here = get_map();
    const auto place = [&](const tripoint_bub_ms& pos, const square& tile) {
        here.ter_set(pos, ter_id(tile.terrain));
        here.furn_set(pos, furn_id(tile.furniture));
    };
    const auto restore_distance = restore_on_out_of_scope(trigdist);
    const auto origin = tripoint_bub_ms(60, 60, 0);
    json.start_array();
    for (const auto circular : {false, true}) {
        const auto option = override_option("CIRCLEDIST", circular ? "true" : "false");
        trigdist = circular;
        for (const auto& from : samples) {
            place(origin, from);
            for (const auto& to : samples) {
                for (const auto diagonal : {false, true}) {
                    const auto target = tripoint_bub_ms(61, diagonal ? 61 : 60, 0);
                    place(target, to);
                    const auto allowed =
                        here.passable_ter_furn(origin) && here.passable_ter_furn(target);
                    json.start_object();
                    json.member("from", std::array{from.terrain, from.furniture});
                    json.member("to", std::array{to.terrain, to.furniture});
                    json.member("circular", circular);
                    json.member("diagonal", diagonal);
                    json.member("moves", allowed ? here.combined_movecost(origin, target) : 0);
                    json.end_object();
                }
            }
        }
    }
    json.end_array();
}

/// Select deterministic tile layers, including a fixed half-turn, a sparse terrain
/// placement and a roof with three nested chunks. Random loot does not affect these tiles.
/// Each scratch constructor owns the generated submaps and never writes to the player's world.
auto write_maps(JsonOut& json) -> void {
    const auto restore_mapgen = restore_on_out_of_scope(disable_mapgen);
    disable_mapgen = false;
    const auto scope = rng_scope(42U);
    json.start_object();
    for (const auto* id :
         {"mil_barracks_roof", "craft_shop_upper_roof", "water_tower_-1zl", "water_tower_4zl",
          "Bastion_Fort_roof_SW", "urban_20_1", "urban_20_2", "lumbermill_1_1_roof",
          "pwr_sub_s_roof", "office_tower_open_air_corner", "s_jewelry_roof"}) {
        CAPTURE(id);
        auto buffer = mapbuffer();
        auto local = mapgen_constructor(buffer);
        local.reset_scratch_omt(
            tripoint_abs_omt(0, 0, 0), ter_id("t_dirt"), furn_id("f_null"), trap_id("tr_null"));
        auto settings = mapgendata(local, mapgendata::dummy_settings);
        REQUIRE(run_mapgen_func(id, settings));
        // The samples all start on non-grass terrain. Catch defaults to a uniform grass field.
        REQUIRE(local.ter(point_omt_ms(0, 0)) != ter_id("t_grass"));
        json.member(id);
        json.start_array();
        for (auto y = 0; y < 24; ++y) {
            for (auto x = 0; x < 24; ++x) {
                const auto p = point_omt_ms(x, y);
                json.write(std::array{local.ter(p).id().str(), local.furn(p).id().str()});
            }
        }
        json.end_array();
    }
    json.end_object();
}

struct placement_sample {
    std::string id;
    bool items = false;
    std::optional<std::string> update = std::nullopt;
};

/// Read the generated map before monster spawn points turn into mobile creatures.
/// These sections have deterministic placements on the selected layer, even when
/// their other layer or terrain uses a different random stream in each engine.
auto write_placements(JsonOut& json) -> void {
    const auto restore_mapgen = restore_on_out_of_scope(disable_mapgen);
    disable_mapgen = false;
    const auto scope = rng_scope(42U);
    const auto density = override_option("SPAWN_DENSITY", "1");
    const auto item_rate = override_option("ITEM_SPAWNRATE", "1");
    const auto wood_rate = override_option("SPAWN_RATE_scrap_wood", "1");
    const auto rock_rate = override_option("SPAWN_RATE_rocks", "1");
    const auto book_rate = override_option("SPAWN_RATE_books", "1");
    const auto electronics_rate = override_option("SPAWN_RATE_scrap_electronics", "1");
    const auto origin = tripoint_abs_omt::zero();
    const auto offsets = point_range<point_omt_sm>(point_omt_sm::zero(), point_omt_sm(1, 1));
    // Use the same update JSON in both engines to isolate guaranteed placements from
    // the random ones on stock maps. Duplicate entries on a square must survive.
    const auto samples = std::array{
        placement_sample{.id = "state_park_0_1", .items = true},
        placement_sample{.id = "debug_ramps"},
        placement_sample{.id = "mil_barracks_roof_2"},
        placement_sample{.id = "fungal_tower"},
        placement_sample{.id = "lab_escape_cells"},
        placement_sample{.id = "aircraft_carrier_2a_3"},
        placement_sample{.id = "item_groups", .items = true, .update = R"({
            "place_items": [
                { "item": "book_motel", "x": 2, "y": 3, "chance": 100, "repeat": 2 },
                { "item": "a_television", "x": 15, "y": 6, "chance": 100 },
                { "item": "stepladder", "x": 0, "y": 23, "chance": 100 }
            ],
            "place_loot": [
                { "group": "book_motel", "x": 19, "y": 21 },
                { "item": "stereo", "x": 11, "y": 12, "repeat": 2 }
            ]
        })"},
        placement_sample{.id = "monster_groups", .update = R"({
            "place_monster": [
                { "group": "GROUP_BEE", "x": 3, "y": 13, "pack_size": 3 },
                { "group": "GROUP_DERMATIK", "x": 23, "y": 0, "repeat": 2 }
            ]
        })"},
        placement_sample{.id = "prison_1_b_9_hidden"}};
    json.start_object();
    for (const auto& sample : samples) {
        CAPTURE(sample.id);
        // Keep the four submaps in a private buffer so their pending spawns are observable.
        auto buffer = mapbuffer();
        for (const auto& offset : offsets) {
            const auto abs = project_combine(origin, offset);
            auto sm = std::make_unique<submap>(abs, buffer.get_dimension_id());
            sm->set_all_ter(ter_id("t_dirt"));
            sm->set_all_furn(furn_id("f_null"));
            sm->set_all_traps(trap_id("tr_null"));
            REQUIRE(buffer.add_submap(abs, sm));
        }
        auto local = mapgen_constructor(buffer);
        REQUIRE(local.bind_omt_for_hook(origin));
        auto settings = mapgendata(local, mapgendata::dummy_settings);
        json.member(sample.id);
        json.start_object();
        if (sample.update) {
            // Catch resets the clock to turn zero, before ordinary group entries unlock.
            // Match CRT's default start eight hours after the cataclysm.
            const auto restore_turn = restore_on_out_of_scope<time_point>(calendar::turn);
            calendar::turn = calendar::start_of_cataclysm + 8_hours;
            auto input = std::istringstream(*sample.update);
            auto reader = JsonIn(input);
            auto update = update_mapgen_function_json(json_source_location{});
            REQUIRE(update.setup_update(reader.get_object()));
            update.finalize_parameters();
            REQUIRE(update.update_map(settings));
            json.member("update", *sample.update);
        } else {
            REQUIRE(run_mapgen_func(sample.id, settings));
        }
        json.member("layer", sample.items ? "item" : "monster");
        json.member("placements");
        json.start_array();
        auto written = 0;
        const auto emit = [&](const point_omt_ms& pos, const auto& type, const auto count) {
            json.start_object();
            json.member("position", pos);
            json.member("id", type.str());
            json.member("count", count);
            json.end_object();
            ++written;
        };
        if (sample.items) {
            for (const auto& pos : local.points_on_zlevel()) {
                for (const auto* it : local.i_at(pos)) { emit(pos, it->typeId(), it->count()); }
            }
        } else {
            for (const auto& offset : offsets) {
                const auto* sm = buffer.lookup_submap_in_memory(project_combine(origin, offset));
                REQUIRE(sm != nullptr);
                for (const auto& spawn : sm->spawns) {
                    emit(project_combine(offset, spawn.pos), spawn.type, spawn.count);
                }
            }
        }
        REQUIRE(written > 0);
        json.end_array();
        json.end_object();
    }
    json.end_object();
}

/// Export finalized creation choices and requirements, including the
/// alternative groups and charges BN resolves after applying migrations.
auto write_creation_and_recipes(JsonOut& json) -> void {
    json.member("professions");
    json.start_object();
    for (const auto& p : profession::get_all()) {
        json.member(p.ident().str());
        json.start_object();
        json.member("points", p.point_cost());
        json.member("traits", p.get_locked_traits());
        json.member("skills");
        json.start_object();
        for (const auto& [id, level] : p.skills()) { json.member(id.str(), level); }
        json.end_object();
        json.end_object();
    }
    json.end_object();
    json.member("scenarios");
    json.start_object();
    for (const auto& scene : scenario::get_all()) {
        json.member(scene.ident().str(), scene.permitted_professions());
    }
    json.end_object();
    json.member("traits");
    json.start_object();
    for (const auto& t : mutation_branch::get_all()) { json.member(t.id.str(), t.startingtrait); }
    json.end_object();
    json.member("recipes");
    json.start_object();
    const auto write_parts = [&](const auto& parts) -> void {
        json.start_array();
        for (const auto& group : parts) {
            json.start_array();
            for (const auto& entry : group) {
                json.start_array();
                json.write(entry.type.str());
                json.write(entry.count);
                if constexpr (requires { entry.recoverable; }) {
                    json.write(entry.recoverable);
                } else {
                    json.write(entry.level);
                }
                json.end_array();
            }
            json.end_array();
        }
        json.end_array();
    };
    const auto write_skills = [&](const auto& levels) -> void {
        json.start_object();
        for (const auto& [id, level] : levels) { json.member(id.str(), level); }
        json.end_object();
    };
    for (const auto& [id, r] : recipe_dict) {
        if (r.obsolete || r.is_nested()) { continue; }
        json.member(id.str());
        json.start_object();
        json.member("result", r.result().str());
        json.member("skill", r.skill_used.str());
        json.member("difficulty", r.difficulty);
        json.member("time", r.time);
        json.member("batch", r.batch_time(6, 1.0f, 0));
        json.member("makes", r.makes_amount());
        json.member("required");
        write_skills(r.required_skills);
        json.member("auto");
        write_skills(r.autolearn_requirements);
        json.member("books");
        write_skills(r.booksets);
        json.member("byproducts");
        write_skills(r.byproducts);
        const auto& parts = r.simple_requirements();
        json.member("tools");
        write_parts(parts.get_tools());
        json.member("components");
        write_parts(parts.get_components());
        json.member("qualities");
        write_parts(parts.get_qualities());
        json.end_object();
    }
    json.end_object();
    json.member("disassembly");
    json.start_object();
    for (const auto* type : item_controller->all()) {
        const auto& r = recipe_dictionary::get_uncraft(type->get_id());
        if (!r || r.obsolete) { continue; }
        json.member(type->get_id().str());
        json.start_array();
        json.write(r.time);
        json.write(r.disassembly_batch_size());
        json.write(r.skill_used.str());
        json.write(r.difficulty);
        json.end_array();
    }
    json.end_object();
}

/// Measure morale and fatigue through the same character used by BN's UI.
/// Also sample both sides of each skill threshold, including overflow.
auto write_training(JsonOut& json) -> void {
    auto& you = get_avatar();
    clear_character(you, false);
    json.start_array();
    for (const auto fatigue : {0, 190, 191, 382, 383, 574, 575, 999, 1000}) {
        you.set_fatigue(fatigue);
        for (const auto mood :
             {-200, -100, -99, -1, 0, 1, 49, 50, 51, 149, 150, 151, 350, 750, 3150}) {
            you.clear_morale();
            you.add_morale(MORALE_FEELING_GOOD, mood, mood);
            json.start_object();
            json.member("morale", you.get_morale_level());
            json.member("fatigue", you.get_fatigue());
            json.member("cap", character_effects::calc_morale_fatigue_cap(you.get_fatigue()));
            json.member("focus", character_effects::calc_focus_equilibrium(you));
            json.end_object();
        }
    }
    for (auto level = 0; level < 10; ++level) {
        const auto threshold = 100 * (level + 1) * (level + 1);
        for (const auto amount : {threshold - 1, threshold, threshold + 1}) {
            auto skill = SkillLevel{};
            skill.level(level);
            skill.train(amount, true);
            json.start_object();
            json.member("level", level);
            json.member("amount", amount);
            json.member("next", skill.level());
            json.member("exercise", skill.exercise(true));
            json.end_object();
        }
    }
    json.end_array();
    clear_character(you, false);
}

/// Read finalized human food and drink slots. Keep the template energy
/// separate from the raw food adjustment and from nutrition calculated from
/// recipe components. Read the bad_food probability by disease id.
auto write_food(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto edible = [](const auto* type) {
        const auto& slot = type->comestible;
        return slot && (slot->comesttype == "FOOD" || slot->comesttype == "DRINK")
            && !type->has_flag(flag_INEDIBLE) && !type->has_flag(flag_NO_INGEST)
            && (type->src.empty() || type->src.back().second != mod_id("test_data"));
    };
    const auto ids =
        item_controller->all() | filter(edible)
        | transform([](const auto* type) { return type->get_id().str(); })
        | ranges::to<std::set<std::string>>();
    json.start_object();
    for (const auto& name : ids) {
        const auto id = itype_id(name);
        const auto& food = *id->comestible;
        const auto disease = diseasetype_id("bad_food");
        json.member(name);
        json.start_object();
        json.member("kcal", food.default_nutrition.kcal);
        json.member("quench", food.quench);
        json.member("portions", food.def_charges);
        json.member("spoils_seconds", to_seconds<int>(food.spoils));
        json.member("healthy", food.healthy);
        json.member("stimulant", food.stim);
        json.member("fatigue_mod", food.fatigue_mod);
        json.member("drink", food.comesttype == "DRINK" && !id->has_flag(flag_USE_EAT_VERB));
        json.member("raw", id->has_flag(flag_RAW) && !id->has_flag(flag_COOKED));
        json.member("unsafe_to_eat", id->has_flag(flag_UNSAFE_CONSUME));
        json.member("parasites", id->has_flag(flag_NO_PARASITES) ? 0 : food.parasites);
        json.member("contamination",
                    food.contamination.contains(disease) ? food.contamination.at(disease) : 0);
        json.end_object();
    }
    json.end_object();
}

/// Export a full year of BN solar transitions. Day, dawn, dusk and night
/// overlap at their endpoints. Preserve both single-precision light values
/// exactly, including moonlight for vision and zero solar power at night.
auto write_calendar(JsonOut& json) -> void {
    REQUIRE_FALSE(calendar::eternal_season());
    REQUIRE(
        calendar::season_length() == time_duration::from_days(get_option<int>("SEASON_LENGTH")));
    const auto days = get_option<int>("INITIAL_DAY") + get_option<int>("SPAWN_DELAY");
    const auto start =
        calendar::turn_zero + days * 1_days + get_option<int>("INITIAL_TIME") * 1_hours;
    const auto midnight = start - time_past_midnight(start);
    auto previous = start;
    const auto sample = [&](const time_point& now) {
        json.start_object();
        json.member("seconds", to_seconds<int>(now - start));
        json.member("days", to_days<int>(now - calendar::turn_zero));
        json.member("year", to_turn<int>(now) / to_turns<int>(calendar::year_length()) + 1);
        json.member("season", static_cast<int>(season_of_year(now)));
        json.member("day", day_of_season<int>(now) + 1);
        json.member("hour", hour_of_day<int>(now));
        json.member("minute", minute_of_hour<int>(now));
        json.member("second", to_seconds<int>(time_past_midnight(now) % 1_minutes));
        json.member("sunrise_minutes", to_minutes<int>(time_past_midnight(sunrise(now))));
        json.member("sunset_minutes", to_minutes<int>(time_past_midnight(sunset(now))));
        json.member("moon_phase", static_cast<int>(get_moon_phase(now)));
        json.member("is_day", is_day(now));
        json.member("is_night", is_night(now));
        json.member("is_dawn", is_dawn(now));
        json.member("is_dusk", is_dusk(now));
        json.member("light_bits", std::bit_cast<std::uint32_t>(sunlight(now)));
        json.member("solar_light_bits", std::bit_cast<std::uint32_t>(sunlight(now, false)));
        json.member("ticks");
        json.start_array();
        for (const auto period : {1_minutes, 7_minutes, 1_hours, 1_days}) {
            json.write(calendar::ticks_between(previous, now, period));
        }
        json.end_array();
        json.end_object();
        previous = now;
    };
    const auto twilight = [&](const time_point& event) {
        for (const auto offset :
             {-1_seconds, 0_seconds, 1_seconds, 30_minutes, 1_hours - 1_seconds, 1_hours,
              1_hours + 1_seconds}) {
            sample(event + offset);
        }
    };
    json.start_array();
    for (const auto offset : {0_seconds, 1_seconds, 59_seconds, 1_minutes, 1_hours}) {
        sample(start + offset);
    }
    for (auto day = midnight + 1_days; day <= midnight + calendar::year_length(); day += 1_days) {
        sample(day);
        twilight(sunrise(day));
        sample(day + 12_hours - 1_seconds);
        sample(day + 12_hours);
        sample(day + 12_hours + 1_seconds);
        twilight(sunset(day));
        sample(day + 1_days - 1_seconds);
    }
    json.end_array();
}

/// Export the skill, time and tile checks from finalized construction records.
/// CRT deliberately handles a subset of the special construction callbacks.
auto write_homestead(JsonOut& json) -> void {
    json.member("construction");
    json.start_object();
    for (const auto& id : constructions::get_all_sorted()) {
        const auto& plan = id.obj();
        json.member(plan.id.str());
        json.start_object();
        json.member("moves", to_moves<int>(plan.time));
        json.member("skills");
        json.start_object();
        for (const auto& [skill, level] : plan.required_skills) { json.member(skill.str(), level); }
        json.end_object();
        json.member("flags", plan.pre_flags);
        json.member("before_terrain", plan.pre_terrain.str());
        json.member("before_furniture", plan.pre_furniture.str());
        json.member("after_terrain", plan.post_terrain.str());
        json.member("after_furniture", plan.post_furniture.str());
        json.end_object();
    }
    json.end_object();
    json.member("seeds");
    json.start_object();
    for (const auto* type : item_controller->all()) {
        if (!type->seed || !type->comestible
            || (!type->src.empty() && type->src.back().second == mod_id("test_data"))) {
            continue;
        }
        const auto& seed = *type->seed;
        json.member(type->get_id().str());
        json.start_object();
        json.member("fruit", seed.fruit_id.str());
        json.member("grow_seconds", to_seconds<int>(seed.grow));
        json.member("required_flag", seed.required_terrain_flag);
        json.member("byproducts", seed.byproducts);
        json.member("spawn_seeds", seed.spawn_seeds);
        json.member("fruit_div", seed.fruit_div);
        json.end_object();
    }
    json.end_object();
    json.member("devices");
    json.start_object();
    for (const auto& tile : furn_t::get_all()) {
        if (!tile.id || !tile.active
            || (!tile.src.empty() && tile.src.back().second == mod_id("test_data"))) {
            continue;
        }
        const auto* device = tile.active.get();
        json.member(tile.id.str());
        json.start_array();
        json.write(device->get_type());
        if (const auto* battery = dynamic_cast<const battery_tile*>(device)) {
            json.write(battery->max_stored);
        } else if (const auto* panel = dynamic_cast<const solar_tile*>(device)) {
            json.write(panel->power);
        } else if (const auto* turbine = dynamic_cast<const wind_tile*>(device)) {
            json.write(turbine->power);
        } else if (const auto* charger = dynamic_cast<const charger_tile*>(device)) {
            json.write(charger->power);
        } else if (const auto* steady = dynamic_cast<const steady_consumer_tile*>(device)) {
            json.write(steady->power);
            json.write(to_seconds<int>(steady->consume_every));
            json.write(steady->transform.id.str());
        } else if (const auto* watcher = dynamic_cast<const charge_watcher_tile*>(device)) {
            json.write(watcher->min_power);
            json.write(watcher->transform.id.str());
        }
        json.end_array();
    }
    json.end_object();
}

/// Compare weather effects by id. The Rust local forecast has no absolute
/// BN world position, so random weather generation is outside this contract.
auto write_climate(JsonOut& json) -> void {
    json.member("conditions");
    json.start_object();
    for (const auto& w : weather_types::get_all()) {
        json.member(w.id.str());
        json.start_array();
        json.write(static_cast<int>(w.precip));
        json.write(w.rains);
        json.write(w.acidic);
        json.write(w.light_modifier);
        json.write(std::lround(w.sight_penalty * 1000.0f));
        json.write(w.sound_attn);
        json.write(w.ranged_penalty);
        json.end_array();
    }
    json.end_object();
    json.member("fields");
    json.start_object();
    for (const auto& id : {fd_fire, fd_smoke, fd_toxic_gas, fd_nuke_gas}) {
        json.member(id->id.str());
        json.start_array();
        for (const auto& level : id->intensity_levels) {
            json.start_array();
            json.write(level.transparent);
            json.write(std::lround(level.light_emitted));
            json.end_array();
        }
        json.end_array();
    }
    json.end_object();
    json.member("warmth");
    json.start_object();
    for (const auto* type : item_controller->all()) {
        if (type->armor && type->armor->warmth != 0
            && (type->src.empty() || type->src.back().second != mod_id("test_data"))) {
            json.member(type->get_id().str(), type->armor->warmth);
        }
    }
    json.end_object();
}

/// The overmap matcher runs against actual rotated BN terrains. A single
/// target is deterministic and needs no access to private location internals.
auto write_access(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    const auto scope = rng_scope(42U);
    json.member("starting_maps");
    json.start_object();
    for (const auto& location : start_locations::get_all()) {
        if (location.targets_count() != 1) { continue; }
        const auto& [target, mode] = location.random_target();
        const auto maps =
            overmap_terrains::get_all()
            | filter([&](const auto& type) { return is_ot_match(target, type.id.id(), mode); })
            | transform(&oter_t::get_mapgen_id) | ranges::to<std::set<std::string>>();
        json.member(location.id.str(), maps);
    }
    json.end_object();
    json.member("vertical");
    json.start_object();
    for (const auto& t : ter_t::get_all()) {
        if (!t.id || (!t.src.empty() && t.src.back().second == mod_id("test_data"))) { continue; }
        const auto land =
            t.movecost > 0 && !t.has_flag(TFLAG_NO_FLOOR) && !t.has_flag(TFLAG_DEEP_WATER)
            && !t.has_flag(TFLAG_WATER_CUBE);
        json.member(t.id.str());
        json.start_array();
        json.write(land && t.has_flag(TFLAG_GOES_UP));
        json.write(land && t.has_flag(TFLAG_GOES_DOWN));
        json.end_array();
    }
    json.end_object();
}

/// Read static mission rewards and deadlines before any random NPC accepts
/// a mission. Check authored class and dialogue ids without translating names.
auto write_community(JsonOut& json) -> void {
    json.member("missions");
    json.start_object();
    for (const auto& m : mission_type::get_all()) {
        json.member(m.id.str());
        json.start_object();
        json.member("value", m.value);
        json.member("goal", io::enum_to_string(m.goal));
        json.member("kills", m.monster_kill_goal);
        json.member("monster", m.monster_type.str());
        json.member("species", m.monster_species.str());
        json.member("item", m.item_id.str());
        json.member("count", m.item_count);
        json.member("low", to_seconds<int>(m.deadline_low));
        json.member("high", to_seconds<int>(m.deadline_high));
        json.member("follow", m.follow_up.str());
        json.end_object();
    }
    json.end_object();
    json.member("npc_classes");
    json.start_object();
    for (const auto& job : npc_class::get_all()) {
        json.member(job.id.str(), job.get_shopkeeper_items().str());
    }
    json.end_object();
    json.member("npc_templates");
    json.start_object();
    for (const auto& id : {"NPC_evac_shelter_survivor", "NPC_homeless_broker", "survivor_camper"}) {
        const auto ref = string_id<npc_template>(id);
        REQUIRE(ref.is_valid());
        const auto& actor = *ref->npc_;
        json.member(id);
        json.start_array();
        json.write(actor.myclass.str());
        json.write(actor.chatbin.first_topic);
        json.write(actor.get_fac_id().str());
        json.write(actor.get_attitude() == NPCATT_KILL);
        json.write(actor.miss_ids);
        json.end_array();
    }
    json.end_object();
}

/// Compare the resolved vehicle definitions rather than random wear, fuel
/// levels or cargo on a newly spawned vehicle.
auto write_vehicle_rules(JsonOut& json) -> void {
    json.member("vehicle_parts");
    json.start_object();
    for (const auto& part : vpart_info::get_all()) {
        json.member(part.id.str());
        json.start_object();
        json.member("item", part.item.str());
        json.member("location", part.location);
        json.member("durability", part.durability);
        json.member("size_ml", units::to_milliliter(part.size));
        json.member("power", part.power);
        json.member("epower", part.epower);
        json.member("consumption", part.energy_consumption);
        json.member("flags", part.get_flags());
        json.end_object();
    }
    json.end_object();
    json.member("vehicle_mounts");
    json.start_object();
    for (const auto& id : vehicle_prototype::get_all()) {
        json.member(id.str());
        json.start_array();
        for (const auto& mount : id->parts) {
            json.start_array();
            json.write(mount.part.str());
            json.write(mount.pos.x());
            json.write(mount.pos.y());
            json.write(mount.fuel.str());
            json.end_array();
        }
        json.end_array();
    }
    json.end_object();
}

/// Read resolved monster actions, including special attacks inherited from
/// a parent. Only melee actors expose a configurable movement cost.
auto write_tactics(JsonOut& json) -> void {
    using namespace std::views;
    json.member("tactics");
    json.start_object();
    for (const auto& t : MonsterGenerator::generator().get_all_mtypes() | filter(reference_mtype)) {
        json.member(t.id.str());
        json.start_object();
        json.member("bash", t.bash_skill);
        json.member("grab", t.grab_strength);
        json.member("attacks");
        json.start_object();
        for (const auto& [id, attack] : t.special_attacks) {
            if (id != "GRAB" && id != "SHRIEK" && id != "bite" && id != "BITE" && id != "scratch") {
                continue;
            }
            json.member(to_lower_case(id));
            json.start_object();
            json.member("cooldown", attack->cooldown);
            if (const auto* melee = dynamic_cast<const melee_actor*>(attack.get())) {
                json.member("cost", melee->move_cost);
            }
            json.end_object();
        }
        json.end_object();
        json.member("life");
        json.start_object();
        json.member("weight_mg", units::to_milligram(t.weight));
        json.member("harvest", t.harvest ? std::optional(t.harvest.str()) : std::nullopt);
        json.member("upgrade");
        if (t.upgrades) {
            json.start_object();
            json.member("days", t.age_grow > 0 ? t.age_grow : t.half_life);
            json.member("half_life", t.age_grow <= 0);
            json.member("group", !t.upgrade_into);
            json.member("target", t.upgrade_into ? t.upgrade_into.str() : t.upgrade_group.str());
            json.end_object();
        } else {
            json.write_null();
        }
        json.end_object();
        json.end_object();
    }
    json.end_object();
    json.member("harvest");
    json.start_object();
    for (const auto& [id, list] : harvest_list::all()) {
        json.member(id.str());
        json.start_array();
        for (const auto& e : list) {
            if (e.mass_ratio > 0
                && (e.type == "flesh" || e.type == "bone" || e.type == "skin"
                    || e.type == "offal")) {
                json.start_object();
                json.member("drop", e.drop);
                json.member("ratio_millionths", std::lround(e.mass_ratio * 1'000'000));
                json.end_object();
            }
        }
        json.end_array();
    }
    json.end_object();
}

/// Emit identifiers as sorted strings even when a native list preserves
/// input order and CRT treats the same relationship as a set.
auto sorted_reference_ids(const auto& values) -> std::set<std::string> {
    namespace ranges = std::ranges;
    using namespace std::views;
    return values | transform([](const auto& id) { return id.str(); })
         | ranges::to<std::set<std::string>>();
}

/// Visit every technique available from a style or weapon. Include unbound
/// techniques explicitly as BN does not expose the technique factory.
auto write_martial(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    auto techniques = std::set<matec_id>{};
    json.member("styles");
    json.start_object();
    for (const auto& id : all_martialart_types()) {
        json.member(id.str());
        json.start_object();
        json.member("techniques", sorted_reference_ids(id->techniques));
        json.member("weapons", sorted_reference_ids(id->weapons));
        json.member("weapon_category", sorted_reference_ids(id->weapon_category));
        json.member("arm_block", id->arm_block);
        json.member("leg_block", id->leg_block);
        json.member("strictly_melee", id->strictly_melee);
        json.member("allow_melee", id->allow_melee);
        const auto& skills = id->autolearn_skills;
        json.member(
            "autolearn_melee",
            skills.size() == 1 && skills.front().first == "melee"
                ? std::optional(skills.front().second)
                : std::nullopt);
        json.end_object();
        techniques.insert(id->techniques.begin(), id->techniques.end());
    }
    json.end_object();
    for (const auto* type : item_controller->all()) {
        techniques.insert(type->techniques.begin(), type->techniques.end());
    }
    for (const auto* id :
         {"tec_none", "tec_break", "tec_counter", "tec_feint", "tec_precise", "GRAB", "VORPAL",
          "WHIP_DISARM"}) {
        techniques.emplace(id);
    }
    json.member("techniques");
    json.start_object();
    const auto& you = get_avatar();
    for (const auto& id : techniques) {
        const auto& req = id->reqs;
        const auto skill = [&](const auto* name) {
            const auto it = ranges::find_if(req.min_skill, [&](const auto& entry) {
                return entry.first.str() == name;
            });
            return it == req.min_skill.end() ? 0 : it->second;
        };
        json.member(id.str());
        json.start_object();
        json.member("melee", skill("melee"));
        json.member("unarmed", skill("unarmed"));
        json.member("melee_allowed", req.melee_allowed);
        json.member("unarmed_allowed", req.unarmed_allowed);
        json.member("unarmed_weapons_allowed", req.unarmed_weapons_allowed);
        json.member("force_unarmed", id->force_unarmed);
        json.member("dodge_counter", id->dodge_counter);
        json.member("block_counter", id->block_counter);
        json.member("grab_break", id->grab_break);
        json.member("knockback", id->knockback_dist);
        json.member("cost_percent", std::lround(id->move_cost_multiplier(you) * 100));
        json.member("damage_percent");
        json.start_array();
        for (const auto kind : {DT_BASH, DT_CUT, DT_STAB}) {
            json.write(std::lround(id->damage_multiplier(you, kind) * 100));
        }
        json.end_array();
        json.end_object();
    }
    json.end_object();
}

/// Compare each intensity separately. A fractional scale is multiplied
/// before truncation and the reduced column can override only one stat.
auto write_survivor_modifiers(JsonOut& json) -> void {
    const auto ids = std::array{
        "dazed",
        "antitoxin",
        "poison",
        "badpoison",
        "tpollen",
        "paralyzepoison",
        "glare",
        "snow_glare",
        "smoke",
        "teargas",
        "spores",
        "visuals",
        "rat",
        "shakes",
        "motor_seizure",
        "slimed",
        "blisters",
        "formication",
        "sap",
        "jetinjector",
        "stimpack",
        "adrenaline",
        "adrenaline_comedown",
        "adrenaline_mycus",
        "meth",
        "cig",
        "cocaine_high",
        "weed_high",
        "drunk",
        "asthma",
        "relax_gas",
        "datura",
        "lack_sleep",
        "zapped",
        "panacea",
        "supercharged",
        "migo_atmosphere",
        "fetid_goop",
        "command_buff"};
    const auto stats = std::array{"STR", "DEX", "PER", "INT", "SPEED"};
    json.member("survivor_modifiers");
    json.start_object();
    for (const auto* const name : ids) {
        const auto id = efftype_id(name);
        REQUIRE(id.is_valid());
        const auto sample =
            effect(&id.obj(), 1_turns, bodypart_str_id::NULL_ID(), 1, calendar::turn);
        REQUIRE(sample.get_max_intensity() > 0);
        json.member(name);
        json.start_array();
        for (auto intensity = 1; intensity <= sample.get_max_intensity(); ++intensity) {
            const auto current =
                effect(&id.obj(), 1_turns, bodypart_str_id::NULL_ID(), intensity, calendar::turn);
            for (const auto reduced : {false, true}) {
                json.start_array();
                for (const auto* const stat : stats) { json.write(current.get_mod(stat, reduced)); }
                json.end_array();
            }
        }
        json.end_array();
    }
    json.end_object();

    // Ask for the configured chance with val=0. This also works for
    // valueless events and preserves a missing chance as zero.
    const auto channels = std::array{
        "H_MOD", "HEALTH", "THIRST", "FATIGUE", "PAIN",   "HURT",
        "SLEEP", "PKILL",  "COUGH",  "VOMIT",   "STAMINA"};
    json.member("survivor_symptoms");
    json.start_object();
    for (const auto* const name : ids) {
        const auto id = efftype_id(name);
        const auto sample =
            effect(&id.obj(), 1_turns, bodypart_str_id::NULL_ID(), 1, calendar::turn);
        json.member(name);
        json.start_array();
        for (auto intensity = 1; intensity <= sample.get_max_intensity(); ++intensity) {
            const auto current =
                effect(&id.obj(), 1_turns, bodypart_str_id::NULL_ID(), intensity, calendar::turn);
            for (const auto reduced : {false, true}) {
                json.start_object();
                for (const auto* const channel : channels) {
                    const auto average = current.get_avg_mod(channel, reduced);
                    const auto minimum = current.get_min_val(channel, reduced);
                    const auto maximum = current.get_max_val(channel, reduced);
                    const auto chance = std::lround(
                        10000 * current.get_percentage(channel, 0, reduced));
                    const auto sizing = current.get_sizing(channel);
                    const auto harmful =
                        std::string_view(channel) == "COUGH" && current.get_harmful_cough();
                    if (average == 0 && minimum == 0 && maximum == 0 && chance == 0 && !sizing
                        && !harmful) {
                        continue;
                    }
                    json.member(channel);
                    json.start_array();
                    json.write(average);
                    json.write(minimum);
                    json.write(maximum);
                    json.write(chance);
                    json.write(static_cast<int>(sizing));
                    json.write(static_cast<int>(harmful));
                    json.end_array();
                }
                json.end_object();
            }
        }
        json.end_array();
    }
    json.end_object();
}

/// BN converts the legacy threshold list to a tier on load. Preserve the
/// resolved tier and compare modifiers in millionths, including penalties.
auto write_mutations(JsonOut& json) -> void {
    json.member("mutations");
    json.start_object();
    for (const auto& m : mutation_branch::get_all()) {
        json.member(m.id.str());
        json.start_object();
        json.member("category", sorted_reference_ids(m.category));
        json.member("types", m.types);
        json.member("prereqs", sorted_reference_ids(m.prereqs));
        json.member("prereqs2", sorted_reference_ids(m.prereqs2));
        json.member("threshold_tier", m.threshold_tier);
        json.member("cancels", sorted_reference_ids(m.cancels));
        json.member("changes_to", sorted_reference_ids(m.replacements));
        json.member("initial_ma_styles", m.initial_ma_styles);
        json.member("valid", m.valid);
        json.member("purifiable", m.purifiable);
        json.member("threshold", m.threshold);
        json.member("profession", m.profession);
        json.member("debug", m.debug);
        const auto modifier = [&](const auto* key, const auto n) {
            json.member(key, std::lround(n * 1'000'000));
        };
        modifier("movecost_modifier", m.movecost_modifier);
        modifier("movecost_flatground_modifier", m.movecost_flatground_modifier);
        modifier("movecost_obstacle_modifier", m.movecost_obstacle_modifier);
        modifier("movecost_swim_modifier", m.movecost_swim_modifier);
        modifier("weight_capacity_modifier", m.weight_capacity_modifier);
        modifier("speed_modifier", m.speed_modifier);
        modifier("attackcost_modifier", m.attackcost_modifier);
        modifier("noise_modifier", m.noise_modifier);
        modifier("metabolism_modifier", m.metabolism_modifier);
        modifier("thirst_modifier", m.thirst_modifier);
        modifier("fatigue_modifier", m.fatigue_modifier);
        modifier("night_vision_range", m.night_vision_range);
        modifier("dodge_modifier", m.dodge_modifier);
        json.end_object();
    }
    json.end_object();
}

/// Compare the installation map in stable body-part order and the power
/// requirements in joules. Evaluate active and passive enchantments separately.
auto write_bionics(JsonOut& json) -> void {
    json.member("bionic_slots");
    json.start_object();
    for (const auto part : all_body_parts) {
        const auto& id = convert_bp(part);
        json.member(id.str(), id->bionic_slots());
    }
    json.end_object();
    json.member("bionics");
    json.start_object();
    const auto parts = [&](const auto* key, const auto& slots) {
        json.member(key);
        json.start_object();
        for (const auto& [part, amount] : slots) { json.member(part.str(), amount); }
        json.end_object();
    };
    const auto& you = get_avatar();
    for (const auto& b : bionic_data::get_all()) {
        json.member(b.id.str());
        json.start_object();
        json.member("flags", sorted_reference_ids(b.flags));
        json.member("required_bionics", sorted_reference_ids(b.required_bionics));
        parts("occupied_bodyparts", b.occupied_bodyparts);
        parts("bash_protec", b.bash_protec);
        parts("cut_protec", b.cut_protec);
        parts("bullet_protec", b.bullet_protec);
        json.member("capacity_j", units::to_joule(b.capacity));
        json.member("activation_j", units::to_joule(b.power_activate));
        json.member("upkeep_j", units::to_joule(b.power_over_time));
        json.member("trigger_j", units::to_joule(b.power_trigger));
        json.member("lift_mg", units::to_milligram(b.weight_capacity_bonus));
        json.member("time", b.charge_time);
        auto always = enchantment{};
        auto active = enchantment{};
        for (const auto& e : b.bio_enchantments) {
            if (e.is_active(you, false)) {
                always.force_add(e);
            } else if (e.is_active(you, true)) {
                active.force_add(e);
            }
        }
        json.member("light", active.get_value_max(enchantment_value_id("LUMINATION")));
        json.member("night_vision", active.get_value_max(enchantment_value_id("NIGHT_VISION")));
        json.member(
            "speed_bonus",
            std::lround(always.get_value_multiply(enchantment_value_id("SPEED")) * 1'000'000));
        json.member(
            "swim_bonus",
            std::lround(
                active.get_value_multiply(enchantment_value_id("SWIM_MOVE_COST")) * 1'000'000));
        json.member("storage_ml", always.get_value_add(enchantment_value_id("CARRY_STORAGE")));
        json.end_object();
    }
    json.end_object();
}

/// The public spell accessors apply rounding and caps at each level. Keep
/// random outcomes out of the sample, exporting their defining values instead.
auto write_spells(JsonOut& json) -> void {
    namespace ranges = std::ranges;
    using namespace std::views;
    auto& you = get_avatar();
    clear_character(you, false);
    const auto names = []<typename E>(const enum_bitset<E>& bits) {
        return all_enum_values<E>() | filter([&](const auto val) { return bits[val]; })
             | transform([](const auto val) { return io::enum_to_string(val); })
             | ranges::to<std::set<std::string>>();
    };
    const auto source = [](const energy_type type) -> std::string {
        switch (type) {
            case hp_energy:
                return "HP";
            case mana_energy:
                return "Mana";
            case stamina_energy:
                return "Stamina";
            case bionic_energy:
                return "Bionic";
            case fatigue_energy:
                return "Fatigue";
            case none_energy:
                return "None";
        }
        return {};
    };
    json.member("spells");
    json.start_object();
    for (const auto& s : spell_type::get_all()) {
        json.member(s.id.str());
        json.start_object();
        json.member("level_cap", s.max_level);
        json.member("source", source(s.energy_source));
        json.member("targets", names(s.valid_targets));
        json.member("flags", names(s.spell_tags));
        json.member("projectile", s.effect_name == "projectile_attack");
        json.member("scale_int", s.scale_int);
        json.member("scale_str", s.scale_str);
        json.member("scale_dex", s.scale_dex);
        json.member("leg_threshold", s.leg_encumbrance_threshold);
        json.member("arm_threshold", s.arm_encumbrance_threshold);
        json.member(
            "pierce",
            std::array{s.min_pierce, s.max_pierce,
                       static_cast<int>(std::lround(s.pierce_increment * 1'000'000))});
        json.member("levels");
        json.start_array();
        auto cast = spell(s.id);
        for (auto level = 0; level <= s.max_level; ++level) {
            cast.set_level(level);
            json.start_object();
            json.member("range", cast.range());
            json.member("cost", cast.energy_cost(you));
            json.member("moves", cast.casting_time(you));
            if (!cast.has_flag(spell_flag::RANDOM_AOE)) { json.member("radius", cast.aoe()); }
            if (cast.has_flag(spell_flag::RANDOM_DAMAGE)) {
                const auto rolled =
                    s.min_damage + static_cast<int>(std::round(level * s.damage_increment));
                json.member(
                    "power",
                    std::array{std::min(rolled, s.max_damage), std::max(rolled, s.max_damage)});
            } else {
                const auto power = cast.damage();
                json.member("power", std::array{power, power});
            }
            json.end_object();
        }
        json.end_array();
        json.end_object();
    }
    json.end_object();
}

/// Keep only modes that draw from the primary gun's magazine. A bayonet
/// or an auxiliary barrel has a separate target and no primary burst size.
auto primary_modes(const item& gun) -> std::map<std::string, int> {
    auto result = std::map<std::string, int>{};
    for (const auto& [id, mode] : gun.gun_all_modes()) {
        if (!mode.melee() && mode.target == &gun) { result.emplace(id.str(), mode.qty); }
    }
    return result;
}

/// Test finalized guns after factory parts have occupied their mounts.
/// Skip guns introduced by the test mod, but keep the original Glock 19
/// whose magazine list is extended by that mod. UPS guns use another power source.
auto write_gun_catalog(JsonOut& json) -> void {
    const auto chamber = fault_id("fault_gun_chamber_spent");
    for (const auto* type : item_controller->all()) {
        if (!type->gun || type->gunmod || type->gun->ups_charges != 0 || type->gun->ammo.empty()
            || (type->gun->clip == 0 && type->magazines.empty())
            || (!type->src.empty() && type->src.front().second == mod_id("test_data"))) {
            continue;
        }
        const auto& slot = *type->gun;
        const auto gun = item::spawn(type->get_id());
        const auto key = "gun." + type->get_id().str() + ".";
        json.member(key + "modes", primary_modes(*gun));
        json.member(key + "durability", slot.durability);
        json.member(key + "tolerance", slot.blackpowder_tolerance);
        json.member(key + "cycle", slot.min_cycle_recoil);
        json.member(key + "chamber", gun->faults_potential().contains(chamber));
        json.member(key + "never_jams", gun->has_flag(flag_NEVER_JAMS));
        json.member(key + "primitive", gun->has_flag(flag_PRIMITIVE_RANGED_WEAPON));
        json.member(key + "non_fouling", gun->has_flag(flag_NON_FOULING));
        json.member(key + "waterproof", gun->has_flag(flag_WATERPROOF_GUN));
        for (const auto* id :
             {"dias", "llink", "universal_autolink", "universal_auto_conversion_kit", "glockswitch",
              "autofire", "waterproof_gunmod", "bottle_suppressor", "filter_suppressor",
              "crafted_suppressor", "shot_crafted_suppressor"}) {
            const auto part = item::spawn(id);
            const auto prefix = key + id;
            const auto fits = gun->is_gunmod_compatible(*part).success();
            json.member(prefix + ".fits", fits);
            if (!fits) { continue; }
            const auto fitted = item::spawn(type->get_id());
            fitted->put_in(item::spawn(*part));
            if (part->has_flag(flag_CONSUMABLE)) {
                json.member(prefix + ".dispersion", fitted->gun_dispersion(false));
            } else if (part->has_flag(flag_WATERPROOF_GUN)) {
                json.member(prefix + ".sealed", fitted->has_flag(flag_WATERPROOF_GUN));
            } else {
                json.member(prefix + ".modes", primary_modes(*fitted));
            }
        }
    }
    for (const auto* id :
         {"crafted_suppressor", "filter_suppressor", "bottle_suppressor",
          "shot_crafted_suppressor"}) {
        const auto part = item::spawn(id);
        const auto key = "part." + part->typeId().str() + ".";
        REQUIRE(part->has_flag(flag_CONSUMABLE));
        json.member(key + "chance", part->type->gunmod->consume_chance);
        json.member(key + "divisor", part->type->gunmod->consume_divisor);
        json.member(key + "max", part->max_damage());
    }
    for (const auto* id : {"223", "bp_223", "556", "9mm", "shot_00", "arrow_wood"}) {
        const auto ammo = item::spawn(id);
        REQUIRE(ammo->is_ammo());
        json.member("loudness." + ammo->typeId().str(), ammo->type->ammo->loudness);
    }
}

/// Exercise magazine selection, clamping and explicit empty loads through
/// the same modifier that BN invokes when it creates loot on a map.
auto write_gun_loot(JsonOut& json) -> void {
    for (const auto* id : {"m4a1", "glock_19", "sw_619", "stanag30"}) {
        for (const auto n : {-1, 0, 5, 38}) {
            auto rule = Item_modifier();
            rule.damage = {2, 2};
            rule.dirt = {427, 427};
            rule.charges = {n, n};
            rule.with_ammo = 100;
            rule.with_magazine = 100;
            const auto gun = rule.modify(item::spawn(id));
            const auto key = string_format("loot.%s.%d.", id, n);
            json.member(key + "rounds", gun->ammo_remaining());
            json.member(key + "ammo", gun->ammo_current().str());
            if (gun->is_gun()) {
                json.member(
                    key + "magazine",
                    gun->magazine_current() ? gun->magazine_current()->typeId().str() : "-");
                json.member(key + "damage", gun->damage() / itype::damage_scale);
                json.member(key + "dirt", gun->get_var("dirt", 0));
            }
        }
    }
}

/// A repeatable trigger sequence with fixed skill, loading and fouling.
struct firearm_sample {
    std::string gun;
    std::string ammo;
    int rounds;
    int skill = 0;
    int dirt = 0;
    std::string part = {};
    int triggers = 1;
};

/// Measure recoil, time and rounds. A second trigger tests casing ejection.
/// A blocked trigger must preserve the consumable, ammunition and fouling.
auto write_trigger(JsonOut& json, const firearm_sample& sample) -> void {
    auto& you = get_avatar();
    clear_character(you, false);
    const auto pos = tripoint_bub_ms(g_half_mapsize_x, g_half_mapsize_y, 0);
    you.setpos(pos);
    auto gun = item::spawn(itype_id(sample.gun));
    gun->ammo_set(itype_id(sample.ammo), sample.rounds);
    if (!sample.part.empty()) { gun->put_in(item::spawn(itype_id(sample.part))); }
    you.set_primary_weapon(std::move(gun));
    you.set_skill_level(skill_id("rifle"), sample.skill);
    auto& held = you.primary_weapon();
    held.set_var("dirt", sample.dirt);
    REQUIRE(held.gun_set_mode(gun_mode_id("AUTO")));
    const auto qty = held.gun_current_mode().qty;
    for (auto n = 0; n < sample.triggers; ++n) {
        const auto scope = rng_scope(1U);
        you.moves = 1000;
        you.recoil = 100;
        const auto recoil = held.gun_recoil(false);
        const auto key = string_format(
            "trigger.%s.%s.%s.%d.%d.%d.%d.", sample.gun, sample.ammo, sample.part, sample.rounds,
            sample.skill, sample.dirt, n);
        json.member(key + "requested", qty);
        json.member(key + "penalty", ranged::burst_penalty(you, held, recoil));
        json.member(key + "fired", ranged::fire_gun(you, pos + tripoint_rel_ms(5, 0, 0), qty));
        json.member(key + "rounds", held.ammo_remaining());
        json.member(key + "moves", 1000 - you.moves);
        json.member(key + "recoil", you.recoil - 100);
        json.member(key + "dirt", held.get_var("dirt", 0));
        json.member(key + "blackpowder", held.has_fault(fault_id("fault_gun_blackpowder")));
        json.member(key + "spent", held.has_fault(fault_id("fault_gun_chamber_spent")));
        if (!sample.part.empty()) {
            json.member(key + "fitted", held.gunmod_find(itype_id(sample.part)) != nullptr);
        }
    }
}

/// Run the native mending activity with real tools and solvents. The
/// pneumatic gun opts out of lubrication, even when cleaning would add it.
auto write_gun_service(JsonOut& json) -> void {
    auto& you = get_avatar();
    for (const auto& [id, fault] : fault::all()) {
        if (!id.str().starts_with("fault_gun_") || id.str() == "fault_gun_clogged") { continue; }
        for (const auto& [name, method] : fault.mending_methods()) {
            for (const auto* type : {"m4a1", "pneumatic_shotgun"}) {
                clear_character(you, false);
                auto gun = item::spawn(type);
                if (id.str() == "fault_gun_chamber_spent"
                    && !gun->faults_potential().contains(id)) {
                    continue;
                }
                you.i_add(item::spawn("screwdriver"));
                you.i_add(item::spawn("pipe_cleaner"));
                you.i_add(item::spawn("vinegar", calendar::turn, 5));
                you.i_add(item::spawn("cooking_oil", calendar::turn, 2));
                you.i_add(item::spawn("rag"));
                gun->faults.emplace(id);
                gun->set_var("dirt", 185);
                if (method.also_mends) { gun->faults.emplace("fault_gun_unlubricated"); }
                auto& target = you.i_add(std::move(gun));
                REQUIRE(method.requirements->can_make_with_inventory(
                    you.crafting_inventory(), is_crafting_component));
                auto act = player_activity(activity_id("ACT_MEND_ITEM"));
                act.name = id.str();
                act.str_values.emplace_back(name);
                act.targets.emplace_back(target);
                activity_handlers::mend_item_finish(&act, &you);
                const auto key = "service." + name + "." + type + ".";
                json.member(key + "moves", to_moves<int>(method.time));
                json.member(key + "remaining", target.has_fault(id));
                json.member(key + "dirt", target.get_var("dirt", 0));
                json.member(key + "unlubricated",
                            target.has_fault(fault_id("fault_gun_unlubricated")));
                json.member(key + "vinegar", you.charges_of(itype_id("vinegar")));
                json.member(key + "oil", you.charges_of(itype_id("cooking_oil")));
                json.member(key + "rag", you.amount_of(itype_id("rag")));
                json.member(key + "driver", you.amount_of(itype_id("screwdriver")));
                json.member(key + "brush", you.amount_of(itype_id("pipe_cleaner")));
            }
        }
    }
}

/// Isolate firing and activity state from the earlier map and character samples.
auto write_firearms(JsonOut& json) -> void {
    const auto scope = rng_scope(42U);
    clear_all_state();
    json.member("firearms");
    json.start_object();
    write_gun_catalog(json);
    write_gun_loot(json);
    for (const auto skill : {0, 4, 10}) {
        for (const auto n : {1, 3, 7}) {
            write_trigger(
                json, {.gun = "ar15", .ammo = "223", .rounds = n, .skill = skill, .part = "dias"});
        }
    }
    for (const auto* ammo : {"223", "bp_223"}) {
        for (const auto dirt : {0, 10000}) {
            write_trigger(
                json,
                {.gun = "m4a1",
                 .ammo = ammo,
                 .rounds = 12,
                 .dirt = dirt,
                 .part = "bottle_suppressor",
                 .triggers = 2});
        }
    }
    write_gun_service(json);
    json.end_object();
}

} // namespace

/// Run explicitly with just crt-compare to check the Rust port against a freshly loaded BN world.
/// The fixture stays in the test user directory so normal Cargo builds need no C++ toolchain.
TEST_CASE("export_rusty_twilight_reference", "[.][crt]") {
    clear_all_state();
    const auto cleanup = on_out_of_scope([]() { clear_all_state(); });
    auto file = std::ofstream(PATH_INFO::user_dir() + "crt-reference.json");
    REQUIRE(file.is_open());
    auto json = JsonOut(file);
    json.start_object();
    json.member("terrain");
    write_layer(json, ter_t::get_all());
    json.member("furniture");
    write_layer(json, furn_t::get_all());
    json.member("zombies");
    write_zombies(json);
    write_monster_definitions(json);
    json.member("monster_drops");
    write_monster_drops(json);
    json.member("items");
    write_items(json);
    json.member("item_definitions");
    write_item_definitions(json);
    json.member("hit_weights");
    json.start_object();
    for (const auto& part : hit_parts()) {
        json.member(part.id().str(), std::lround(part->hit_size_relative[1] * 100.0f));
    }
    json.end_object();
    json.member("lines");
    write_lines(json);
    json.member("steps");
    write_steps(json);
    json.member("maps");
    write_maps(json);
    json.member("spawns");
    write_placements(json);
    json.member("survivor");
    write_survivor(json);
    json.member("movement");
    write_movement(json);
    json.member("item_access");
    write_item_access(json);
    json.member("carry");
    write_carry(json);
    json.member("containers");
    write_containers(json);
    json.member("batteries");
    write_batteries(json);
    json.member("weapon_damage");
    write_weapon_damage(json);
    json.member("hand_armor");
    write_hand_armor(json);
    json.member("burden");
    write_burden(json);
    json.member("injuries");
    write_injuries(json);
    json.member("combat");
    write_combat(json);
    json.member("ranged");
    write_ranged(json);
    json.member("calendar");
    write_calendar(json);
    json.member("food");
    write_food(json);
    json.member("training");
    write_training(json);
    write_creation_and_recipes(json);
    write_homestead(json);
    write_climate(json);
    write_access(json);
    write_community(json);
    write_vehicle_rules(json);
    write_tactics(json);
    write_martial(json);
    write_survivor_modifiers(json);
    write_mutations(json);
    write_bionics(json);
    write_spells(json);
    write_firearms(json);
    json.end_object();
    file.close();
    REQUIRE(file.good());
}

/// Use a trained real avatar so the shield always catches the blow to the torso.
/// Hitting its own arm must apply only the skill factor before armor is resolved.
TEST_CASE("rusty_twilight_active_shield_coverage", "[.][crt]") {
    clear_all_state();
    const auto cleanup = on_out_of_scope([]() { clear_all_state(); });
    auto& you = get_avatar();
    clear_character(you, false);
    const auto scope = rng_scope(42U);
    auto enemy = monster(mtype_id("mon_zombie"), tripoint_bub_ms(60, 60, 0));
    REQUIRE_FALSE(you.wear_item(item::spawn("shield_riot"), false));
    auto& shield = you.best_shield();
    REQUIRE(shield.typeId() == itype_id("shield_riot"));
    CHECK(shield.get_avg_coverage() == 100);
    CHECK(you.get_str() == 8);
    auto arm = bodypart_id(shield.covers(body_part_arm_l) ? body_part_arm_l : body_part_arm_r);
    auto torso = bodypart_id(body_part_torso);
    you.set_skill_level(skill_id("melee"), 10);
    auto damage = damage_instance(DT_BASH, 40.0f, 1.0f);
    damage.add_damage(DT_ACID, 20.0f);
    you.blocks_left = 1;
    REQUIRE(you.block_hit(&enemy, torso, damage));
    CHECK(you.blocks_left == 0);
    CHECK(damage.type_damage(DT_BASH)
          == Approx((41.0f - shield.bash_resist()) * logarithmic_range(0, 40, 26)));
    CHECK(damage.type_damage(DT_ACID) == Approx(20.0f));
    CHECK_FALSE(you.block_hit(&enemy, torso, damage));
    auto covered = damage_instance(DT_BASH, 40.0f);
    you.blocks_left = 1;
    REQUIRE(you.block_hit(&enemy, arm, covered));
    CHECK(covered.type_damage(DT_BASH) == Approx(40.0f * logarithmic_range(0, 40, 26)));
    auto projectile = damage_instance(DT_BULLET, 40.0f, 2.0f);
    CHECK_FALSE(you.block_ranged_hit(&enemy, arm, projectile));
    auto intercepted = false;
    for (auto attempt = 0; attempt < 20 && !intercepted; ++attempt) {
        intercepted = you.block_ranged_hit(&enemy, torso, projectile);
    }
    REQUIRE(intercepted);
    CHECK(projectile.type_damage(DT_BULLET)
          == Approx(40.0f - std::max(0, shield.bullet_resist() - 2)));
    CHECK(projectile.get_armor_pen(DT_BULLET) == Approx(std::max(0, 2 - shield.bullet_resist())));
    REQUIRE_FALSE(you.wield(item::spawn("bat")));
    REQUIRE(you.best_shield().typeId() == itype_id("shield_riot"));
    damage = damage_instance(DT_ACID, 20.0f);
    damage.add_damage(DT_ELECTRIC, 20.0f);
    you.blocks_left = 1;
    REQUIRE(you.block_hit(&enemy, torso, damage));
    CHECK(damage.type_damage(DT_ACID) == Approx(4.0f));
    CHECK(damage.type_damage(DT_ELECTRIC) == Approx(4.0f));
    you.set_part_hp_cur(arm, you.get_part_hp_max(arm) / 8);
    CHECK(you.best_shield().typeId() == itype_id("bat"));
    you.set_part_hp_cur(arm, you.get_part_hp_max(arm) / 8 + 1);
    CHECK(you.best_shield().typeId() == itype_id("shield_riot"));
}

/// The ten-day removal check is strict. A body that can still revive
/// survives that deadline until pulping turns off revival.
TEST_CASE("rusty_twilight_rotting_body_deadlines", "[.][crt]") {
    const auto scope = rng_scope(42U);
    const auto body = item::make_corpse(mtype_id("mon_zombie"), calendar::turn);
    REQUIRE(body->goes_bad());
    CHECK(body->get_shelf_life() == 24_hours);
    body->set_rot(10_days + 1_turns);
    REQUIRE(body->can_revive());
    CHECK_FALSE(body->has_rotten_away());
    body->set_flag(flag_PULPED);
    CHECK_FALSE(body->can_revive());
    body->set_rot(10_days);
    CHECK_FALSE(body->has_rotten_away());
    body->set_rot(10_days + 1_turns);
    CHECK(body->has_rotten_away());
}
