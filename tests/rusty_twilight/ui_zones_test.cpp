#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "cata_utility.h"
#    include "clzones.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units_angle.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vpart_position.h"

#    include <algorithm>
#    include <array>
#    include <filesystem>
#    include <sstream>
#    include <string>
#    include <unordered_set>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;
using tiles = std::unordered_set<tripoint_abs_ms>;

auto manager() -> zone_manager& { return zone_manager::get_manager(); }

/// Read zone options from JSON, because the menu that sets them needs a player.
auto options_of(const std::string& type, const std::string& text) -> shared_ptr_fast<zone_options> {
    auto options = zone_options::create(zone_type_id(type));
    auto in = std::istringstream(text);
    auto reader = JsonIn(in);
    options->deserialize(reader.get_object());
    return options;
}

/// The text that BN writes to the .zones.json file. Vehicle zones are not in it.
auto zone_text() -> std::string {
    auto out = std::ostringstream();
    auto json = JsonOut(out);
    manager().serialize(json);
    return out.str();
}

/// Names of the survivor's zones in menu order. Vehicle zones come last.
auto names() -> std::vector<std::string> {
    auto result = std::vector<std::string>();
    for (const auto& zone : manager().get_zones()) { result.push_back(zone.get().get_name()); }
    return result;
}

auto zone(const std::string& name) -> zone_data& {
    CAPTURE(name);
    auto zones = manager().get_zones();
    const auto it = std::ranges::find_if(zones, [&](const auto& entry) {
        return entry.get().get_name() == name;
    });
    REQUIRE(it != zones.end());
    return it->get();
}

auto mark_of(const std::string& name) -> std::string {
    const auto* const option = dynamic_cast<const mark_option*>(&zone(name).get_options());
    REQUIRE(option != nullptr);
    return option->get_mark();
}

/// Answer "Save changes?" with yes, then read the file as a loaded game does. g->save() does not
/// write zones: only the zone menu does.
auto save_and_reload() -> void {
    const auto before = zone_text();
    const auto order = names();
    REQUIRE(manager().save_zones());
    zone_manager::reset_manager();
    manager().load_zones();
    CHECK(zone_text() == before);
    CHECK(names() == order);
}

auto capture_zones(const native_saves& saves, const std::string& stage) -> void {
    save_and_reload();
    saves.capture(stage);
    auto files = std::filesystem::directory_iterator(
        std::filesystem::path(PATH_INFO::user_dir()) / stage);
    CHECK(std::ranges::any_of(files, [](const auto& file) {
        return file.path().filename().string().ends_with(".zones.json");
    }));
}

/// An item and the zone type that BN picks for it in each stage. Empty text means no zone.
struct goods {
    std::string name;
    detached_ptr<item> it;
    std::array<std::string, 6> zones;
};

/// Set up one zone of each kind, then switch them off in steps. Each step shows the next zone type
/// that BN tries for an item.
auto sort_goods(const native_saves& saves, const tripoint_abs_ms& origin) -> void {
    const auto can = itype_id("can_medium");
    const auto rows = std::array{
        goods{.name = "apple",
              .it = item::spawn("apple"),
              .zones = {"LOOT_CUSTOM", "LOOT_CUSTOM", "LOOT_PFOOD", "LOOT_FOOD", "LOOT_DUMP", ""}},
        goods{.name = "milk",
              .it = item::spawn("milk"),
              .zones = {"LOOT_PDRINK", "LOOT_DRINK", "LOOT_PFOOD", "LOOT_FOOD", "LOOT_DUMP", ""}},
        goods{.name = "cola",
              .it = item::spawn("cola"),
              .zones = {"LOOT_DRINK", "LOOT_DRINK", "LOOT_FOOD", "LOOT_FOOD", "LOOT_DUMP", ""}},
        goods{.name = "open beans",
              .it = item::spawn("can_beans"),
              .zones = {"LOOT_PFOOD", "LOOT_PFOOD", "LOOT_PFOOD", "LOOT_FOOD", "LOOT_DUMP", ""}},
        goods{.name = "canned beans",
              .it = item::in_container(can, item::spawn("can_beans")),
              .zones = {"LOOT_FOOD", "LOOT_FOOD", "LOOT_FOOD", "LOOT_FOOD", "LOOT_DUMP", ""}},
        goods{.name = "log",
              .it = item::spawn("log"),
              .zones = {"LOOT_WOOD", "LOOT_SCRAP_WOOD", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", ""}},
        goods{.name = "corpse",
              .it = item::make_corpse(mtype_id("mon_zombie")),
              .zones = {"LOOT_CORPSE", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", ""}},
        goods{.name = "hammer",
              .it = item::spawn("hammer"),
              .zones = {"LOOT_CUSTOM", "LOOT_WORKSHOP_TOOLS", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP",
                        ""}},
        goods{.name = "seeds",
              .it = item::spawn("seed_wheat"),
              .zones = {"LOOT_SEEDS", "LOOT_SEEDS", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", ""}},
        goods{.name = "rock",
              .it = item::spawn("rock"),
              .zones = {"LOOT_CUSTOM", "LOOT_CUSTOM", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", ""}},
        goods{.name = "rag",
              .it = item::spawn("rag"),
              .zones = {"LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", "LOOT_DUMP", ""}}};
    struct step {
        std::string stage;
        std::vector<std::string> off;
    };
    const auto steps = std::array<step, 6>{
        {{.stage = "zoned", .off = {}},
         {.stage = "second", .off = {"Fruit", "Cart", "Woodpile", "Morgue", "Cooler"}},
         {.stage = "third", .off = {"Bar", "Planks", "Shed", "Rocks"}},
         {.stage = "food", .off = {"Cellar"}},
         {.stage = "dump", .off = {"Kitchen"}},
         {.stage = "none", .off = {"Dump"}}}};
    for (auto i = size_t{0}; i < steps.size(); ++i) {
        CAPTURE(steps[i].stage);
        for (const auto& name : steps[i].off) { zone(name).set_enabled(false); }
        capture_zones(saves, steps[i].stage);
        for (const auto& name : steps[i].off) { CHECK_FALSE(zone(name).get_enabled()); }
        for (const auto& row : rows) {
            CAPTURE(row.name);
            CHECK(manager().get_near_zone_type_for_item(*row.it, origin)
                  == zone_type_id(row.zones[i]));
        }
    }
}

/// Save every kind of zone that the menu can make: loot types, two filters that share a square, a
/// farm plot, a blueprint, a set of categories, a zone of another faction and a zone on a cart.
/// Then switch zones off step by step, edit the list and turn the ground under two zones. Each
/// stage saves the world, so CRT can import the same zones and ask the same questions. No result
/// depends on a random draw.
TEST_CASE_METHOD(native_saves, "rusty_twilight_zones", "[.][crt_native_zones]") {
    prepare("CRT Warden", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    zone_manager::reset_manager();
    const auto forget = on_out_of_scope([]() { zone_manager::reset_manager(); });
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.abs_pos();
    const auto at = [&](const int x, const int y) { return origin + point(x, y); };
    const auto custom = zone_type_id("LOOT_CUSTOM");
    const auto apple = item::spawn("apple");
    const auto rock = item::spawn("rock");
    capture("empty");

    struct plan {
        std::string name;
        std::string type;
        point first;
        point last;
        std::string options = "{}";
        faction_id owner = your_fac;
    };
    const auto plans = std::vector<plan>{
        {.name = "Kitchen", .type = "LOOT_FOOD", .first = {-3, -3}, .last = {-2, -2}},
        {.name = "Cellar", .type = "LOOT_PFOOD", .first = {-3, -1}, .last = {-3, -1}},
        {.name = "Bar", .type = "LOOT_DRINK", .first = {-3, 0}, .last = {-3, 0}},
        {.name = "Cooler", .type = "LOOT_PDRINK", .first = {-3, 1}, .last = {-3, 1}},
        {.name = "Woodpile", .type = "LOOT_WOOD", .first = {-3, 2}, .last = {-3, 2}},
        {.name = "Planks", .type = "LOOT_SCRAP_WOOD", .first = {-3, 3}, .last = {-3, 3}},
        {.name = "Morgue", .type = "LOOT_CORPSE", .first = {3, -3}, .last = {3, -3}},
        {.name = "Fruit",
         .type = "LOOT_CUSTOM",
         .first = {3, -1},
         .last = {3, 0},
         .options = R"({ "mark": "apple" })"},
        {.name = "Rocks",
         .type = "LOOT_CUSTOM",
         .first = {3, 0},
         .last = {3, 1},
         .options = R"({ "mark": "rock" })"},
        {.name = "Field",
         .type = "FARM_PLOT",
         .first = {1, 2},
         .last = {2, 3},
         .options = R"({ "mark": "wheat", "seed": "seed_wheat" })"},
        {.name = "Bench",
         .type = "CONSTRUCTION_BLUEPRINT",
         .first = {-2, 1},
         .last = {0, 3},
         .options = R"({ "mark": "f_chair", "group": "build_chair", "index": "constr_chair",
                         "layout": "rectangle_border" })"},
        {.name = "Shed",
         .type = "LOOT_CATEGORIES",
         .first = {3, 3},
         .last = {3, 3},
         .options = R"({ "categories": [ "LOOT_WORKSHOP_TOOLS", "LOOT_SEEDS" ] })"},
        {.name = "Dump", .type = "LOOT_DUMP", .first = {0, -3}, .last = {0, -3}},
        {.name = "Store",
         .type = "LOOT_FOOD",
         .first = {1, -3},
         .last = {1, -3},
         .owner = faction_id("free_merchants")}};
    for (const auto& row : plans) {
        manager().add(row.name, zone_type_id(row.type), row.owner, false, true, origin + row.first,
                      origin + row.last, options_of(row.type, row.options));
    }
    // zone_manager::add asks the player before it binds a zone to a cart. Bind it as "yes" does.
    const auto cart = at(2, -2);
    REQUIRE(here.add_vehicle(vproto_id("wheelbarrow"), abs_to_bub(cart), 0_degrees, 0, 0));
    const auto cargo = here.veh_at(cart).part_with_feature("CARGO", false);
    REQUIRE(cargo.has_value());
    {
        auto bound = zone_data(
            "Cart", custom, your_fac, false, true, cart, cart,
            options_of("LOOT_CUSTOM", R"({ "mark": "hammer" })"));
        bound.set_dimension(here.get_bound_dimension());
        manager().create_vehicle_loot_zone(cargo->vehicle(), cargo->mount(), bound);
    }
    const auto everything = std::vector<std::string>{
        "Kitchen", "Cellar", "Bar",   "Cooler", "Woodpile", "Planks", "Morgue",
        "Fruit",   "Rocks",  "Field", "Bench",  "Shed",     "Dump",   "Cart"};
    save_and_reload();
    CHECK(names() == everything);
    CHECK(manager().get_zones(faction_id("free_merchants")).size() == 1);
    CHECK(zone("Cart").get_is_vehicle());
    CHECK(zone("Cart").get_start_point() == cart);
    CHECK(mark_of("Cart") == "hammer");
    CHECK(mark_of("Fruit") == "apple");
    CHECK(mark_of("Field") == "wheat");
    CHECK(mark_of("Bench") == "f_chair");
    CHECK(zone("Kitchen").get_start_point() == at(-3, -3));
    CHECK(zone("Kitchen").get_end_point() == at(-2, -2));

    // The first zone in the list filters a shared square, but a query without a type finds the
    // last one.
    REQUIRE(manager().get_zone_at(at(3, 0)) != nullptr);
    CHECK(manager().get_zone_at(at(3, 0))->get_name() == "Rocks");
    REQUIRE(manager().get_zone_at(at(3, 0), custom) != nullptr);
    CHECK(manager().get_zone_at(at(3, 0), custom)->get_name() == "Fruit");
    CHECK(manager().custom_loot_has(at(3, 0), &*apple));
    CHECK_FALSE(manager().custom_loot_has(at(3, 0), &*rock));
    CHECK(manager().get_near(custom, origin, 10, &*apple) == tiles{at(3, -1), at(3, 0)});
    CHECK(manager().get_near(custom, origin, 10, &*rock) == tiles{at(3, 1)});
    // A blueprint of a border leaves its middle free.
    const auto blueprint = zone_type_id("CONSTRUCTION_BLUEPRINT");
    CHECK(manager().has(blueprint, at(-2, 1)));
    CHECK_FALSE(manager().has(blueprint, at(-1, 2)));
    CHECK(manager().get_zone_at(at(-1, 2)) == nullptr);
    // has_near reaches 10 squares on one level. The search for an item reaches other levels too.
    const auto morgue = zone_type_id("LOOT_CORPSE");
    const auto corpse = item::make_corpse(mtype_id("mon_zombie"));
    const auto above = origin + tripoint(0, 0, 1);
    CHECK(manager().has_near(morgue, at(13, -3)));
    CHECK_FALSE(manager().has_near(morgue, at(14, -3)));
    CHECK_FALSE(manager().has_near(morgue, above));
    CHECK(manager().get_near_zone_type_for_item(*corpse, above) == morgue);

    // Answer "Save changes?" with no: both the file's zones and the cart's zone come back.
    manager().remove(zone("Kitchen"));
    manager().remove(zone("Cart"));
    zone("Bar").set_enabled(false);
    CHECK(names().size() == everything.size() - 2);
    manager().load_zones();
    CHECK(names() == everything);
    CHECK(zone("Bar").get_enabled());
    CHECK(mark_of("Cart") == "hammer");

    // "Fruit" is off from the second stage on, yet it still filters the square that it shares with
    // "Rocks". So an apple keeps a custom zone until "Rocks" is off too.
    sort_goods(*this, origin);

    for (const auto& name : everything) { zone(name).set_enabled(true); }
    // The menu asks for a new name or type, which a test cannot answer. Write the same fields: a
    // new name keeps the options, and a new type starts with empty ones.
    const auto rewrite = [&](zone_data& old, const std::string& name, const zone_type_id& type) {
        auto next = zone_data(
            name, type, old.get_faction(), old.get_invert(), old.get_enabled(),
            old.get_start_point(), old.get_end_point(),
            type == old.get_type() ? old.get_options_ptr() : zone_options::create(type));
        next.set_dimension(old.get_dimension());
        old = next;
    };
    rewrite(zone("Kitchen"), "Pantry", zone_type_id("LOOT_FOOD"));
    rewrite(zone("Field"), "Field", zone_type_id("NO_AUTO_PICKUP"));
    manager().swap(zone("Fruit"), zone("Rocks"));
    zone("Morgue").set_position({at(2, -3), at(3, -3)});
    CHECK(manager().remove(zone("Dump")));
    CHECK(manager().remove(zone("Cart")));
    capture_zones(*this, "edited");
    CHECK(
        names()
        == std::vector<std::string>{
            "Pantry", "Cellar", "Bar", "Cooler", "Woodpile", "Planks", "Morgue", "Rocks", "Fruit",
            "Field", "Bench", "Shed"});
    CHECK(manager().has(zone_type_id("LOOT_FOOD"), at(-3, -3)));
    CHECK(manager().has(zone_type_id("NO_AUTO_PICKUP"), at(1, 2)));
    CHECK_FALSE(manager().has_defined(zone_type_id("FARM_PLOT")));
    CHECK_FALSE(zone("Field").has_options());
    CHECK(manager().get_near(morgue, origin) == tiles{at(2, -3), at(3, -3)});
    CHECK_FALSE(manager().has(custom, cart));
    CHECK(manager().custom_loot_has(at(3, 0), &*rock));
    CHECK_FALSE(manager().custom_loot_has(at(3, 0), &*apple));
    CHECK(manager().get_near_zone_type_for_item(*item::spawn("rag"), origin) == zone_type_id());

    // rotate_zones turns the first 24x24 squares of a map. The room lies outside of them. A square
    // zone in the middle stays, and a 4x2 zone becomes 2x4.
    REQUIRE(who.bub_pos().x() >= 27);
    REQUIRE(who.bub_pos().y() >= 27);
    const auto corner = [&](const int x, const int y) {
        return map_local_to_abs(here, tripoint_bub_ms(x, y, 0));
    };
    const auto books = zone_type_id("LOOT_BOOKS");
    manager().add("Barn", books, your_fac, false, true, corner(2, 3), corner(5, 4));
    manager().add("Yard", books, your_fac, false, true, corner(8, 8), corner(15, 15));
    capture_zones(*this, "straight");
    manager().rotate_zones(here, 1);
    capture_zones(*this, "turned");
    CHECK(zone("Barn").get_start_point() == corner(19, 2));
    CHECK(zone("Barn").get_end_point() == corner(20, 5));
    CHECK(zone("Yard").get_start_point() == corner(8, 8));
    CHECK(zone("Yard").get_end_point() == corner(15, 15));
    CHECK(zone("Pantry").get_start_point() == at(-3, -3));
}

} // namespace
#endif
