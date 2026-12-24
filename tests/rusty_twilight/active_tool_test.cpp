#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "flag.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <iostream>
#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A lit tool with `charges` in a fresh light battery cell.
auto powered(const std::string& id, const int charges) -> detached_ptr<item> {
    auto cell = item::spawn("light_battery_cell", calendar::turn);
    cell->ammo_set(itype_id("battery"), charges);
    auto tool = item::spawn(id, calendar::turn);
    tool->put_in(std::move(cell));
    tool->activate();
    return tool;
}

/// A lit tool that burns its own charges.
auto burning(const std::string& id, const int charges) -> detached_ptr<item> {
    auto tool = item::spawn(id, calendar::turn, charges);
    tool->activate();
    return tool;
}

/// One line for each item: what it is, what is left and how far its clocks ran.
auto state_of(const item& it) -> std::string {
    auto text =
        it.typeId().str() + " active " + std::to_string(it.is_active()) + " charges "
        + std::to_string(it.ammo_remaining()) + " counter " + std::to_string(it.get_counter())
        + " wet " + std::to_string(it.has_flag(flag_WET));
    return text;
}

/// BN saves a running tool as `active` with its charges, `turns_active` (tools that use a charge
/// each N turns) and `item_counter` (countdowns, wet towels, lit cigarettes). Save such items
/// carried and on the ground, then let BN run them for 400 turns and record the turn at which
/// each one changes its type. A tool without power switches back and a timer ends once.
TEST_CASE_METHOD(native_saves, "rusty_twilight_active_tools", "[.][crt_native_active_tool]") {
    prepare("CRT Night Shift", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto yard = origin + point(2, 0);
    const auto roll = rng_scope{2654435761U};
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));

    who.i_add(powered("flashlight_on", 100));
    who.i_add(powered("flashlight_on", 2));
    who.i_add(burning("torch_lit", 5));
    auto towel = item::spawn("towel", calendar::turn);
    towel->convert(itype_id("towel_wet"));
    towel->set_flag(flag_WET);
    towel->activate();
    towel->set_counter(30);
    who.i_add(std::move(towel));
    auto cigarette = item::spawn("cig_lit", calendar::turn);
    cigarette->activate();
    cigarette->set_counter(60);
    who.i_add(std::move(cigarette));

    here.add_item(yard, burning("glowstick_lit", 3));
    here.add_item(yard, burning("oil_lamp_on", 200));
    here.add_item(yard, powered("electric_lantern_on", 50));
    here.add_item(yard, powered("noise_emitter_on", 50));
    here.add_item(yard, powered("radio_on", 50));
    auto smoke = item::spawn("smokebomb_act", calendar::turn);
    smoke->activate();
    smoke->set_counter(40);
    here.add_item(yard, std::move(smoke));

    const auto everything = [&]() {
        auto lines = std::vector<std::string>();
        for (const auto* const it : who.all_items()) {
            if (it->typeId() == itype_id("backpack") || it->typeId() == itype_id("jacket_leather")
                || it->typeId() == itype_id("light_battery_cell")
                || it->typeId() == itype_id("battery")) {
                continue;
            }
            lines.push_back("carried | " + state_of(*it));
        }
        for (const auto* const it : here.i_at(yard)) {
            lines.push_back("ground | " + state_of(*it));
        }
        return lines;
    };
    const auto types = [&]() {
        auto count = std::map<std::string, int>();
        for (const auto& line : everything()) {
            const auto end = line.find(" active ");
            ++count[line.substr(0, end)];
        }
        return count;
    };
    const auto record = [&](const std::string& stage) {
        for (const auto& line : everything()) {
            std::cout << "active " << stage << " | " << line << "\n";
        }
        capture(stage);
    };
    record("before");

    auto last = types();
    const auto pass = [&](const int from, const int to) {
        for (auto turn = from; turn <= to; ++turn) {
            calendar::turn += 1_turns;
            here.process_items();
            who.process_items();
            auto now = types();
            if (now == last) { continue; }
            for (const auto& [name, n] : last) {
                const auto left = now.contains(name) ? now.at(name) : 0;
                if (left < n) { std::cout << "active turn " << turn << " ends " << name << "\n"; }
            }
            for (const auto& [name, n] : now) {
                const auto had = last.contains(name) ? last.at(name) : 0;
                if (had < n) { std::cout << "active turn " << turn << " begins " << name << "\n"; }
            }
            last = now;
        }
    };
    pass(1, 10);
    set_time(calendar::turn);
    record("running");
    pass(11, 400);
    set_time(calendar::turn);
    record("after");
}

} // namespace
#endif
