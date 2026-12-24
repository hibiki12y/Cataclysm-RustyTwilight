#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "activity_actor_definitions.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "clzones.h"
#    include "faction.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "player.h"
#    include "player_activity.h"
#    include "type_id.h"

#    include <iostream>
#    include <memory>
#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto text_of(const player_activity& act) -> std::string {
    auto out = std::ostringstream{};
    JsonOut json(out);
    act.serialize(json);
    return out.str();
}

auto show(const std::string& stage, Character& who) -> void {
    std::cout << "MEASURE backlog " << stage << " turn " << to_turn<int>(calendar::turn)
              << " activity " << (who.activity ? text_of(*who.activity) : std::string("none"))
              << std::endl;
    auto n = 0;
    for (const auto& act : who.backlog) {
        std::cout << "MEASURE backlog " << stage << " backlog[" << n++ << "] " << text_of(*act)
                  << std::endl;
    }
    if (n == 0) { std::cout << "MEASURE backlog " << stage << " backlog empty" << std::endl; }
}

/// Let the running activity act for some turns with 100 moves each.
auto work(player& who, const int turns) -> void {
    for (auto n = 0; n < turns && who.activity && !who.activity->is_null(); ++n) {
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
    }
    who.set_moves(0);
}

/// Interrupt reading, training and waiting in turn and resume them; then save running and
/// interrupted hacksaw, bolt cutter, torch and loot sorting work, of the survivor and of a
/// resident.
TEST_CASE_METHOD(native_saves, "rusty_twilight_backlog", "[.][crt_native_npc_backlog]") {
    prepare("CRT Busy", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& here = get_map();
    auto& who = get_avatar();
    const auto at = who.bub_pos();
    here.build_map_cache(0);

    const auto id = here.place_npc(
        at + point(0, 2), string_id<npc_template>("NPC_evac_shelter_survivor"), true);
    g->load_npcs();
    auto* const guy = g->find_npc(id);
    REQUIRE(guy != nullptr);
    guy->name = "CRT Helper";
    guy->chatbin.missions.clear();
    guy->chatbin.missions_assigned.clear();
    guy->set_attitude(NPCATT_FOLLOW);
    guy->set_fac(faction_id("your_followers"));

    const auto training = [&] {
        auto act = std::make_unique<player_activity>(
            activity_id("ACT_TRAIN"), to_moves<int>(1_hours), guy->getID().get_value(), 0,
            "mechanics");
        act->values.push_back(1);
        return act;
    };

    auto& book = who.i_add(item::spawn("manual_mechanics"));
    who.do_read(&book);
    who.cancel_activity();
    who.backlog.clear();
    const auto wait = [&] {
        who.assign_activity(activity_id("ACT_WAIT"), to_moves<int>(30_minutes), 0);
    };

    // A new activity over a running one keeps the old one; a cancel drops all the older ones.
    REQUIRE(who.read(&book, true));
    work(who, 100);
    show("reading 100 turns", who);
    who.assign_activity(training());
    work(who, 60);
    show("training over reading", who);
    wait();
    work(who, 45);
    show("waiting over training", who);
    capture("queue_of_three");
    who.cancel_activity();
    show("waiting cancelled", who);
    who.backlog.clear();

    // Each activity cancelled and assigned again.
    REQUIRE(who.read(&book, true));
    work(who, 100);
    who.cancel_activity();
    show("reading cancelled", who);
    capture("read_interrupted");
    REQUIRE(who.read(&book, true));
    show("reading assigned again", who);
    who.cancel_activity();
    who.backlog.clear();
    who.assign_activity(training());
    work(who, 60);
    who.cancel_activity();
    show("training cancelled", who);
    capture("train_interrupted");
    who.assign_activity(training());
    show("training assigned again", who);
    work(who, 10);
    show("training resumed plus 10 turns", who);
    who.cancel_activity();
    who.backlog.clear();
    wait();
    work(who, 45);
    who.cancel_activity();
    show("waiting cancelled alone", who);
    capture("wait_interrupted");
    wait();
    show("wait assigned again", who);
    who.cancel_activity();
    show("wait cancelled again", who);
    // Only the first entry of the backlog can be resumed.
    who.assign_activity(training());
    show("training assigned behind the waits", who);
    who.cancel_activity();
    who.backlog.clear();

    const auto bars = at + point_east;
    const auto fence = at + point_west;
    here.ter_set(bars, ter_id("t_window_bars"));
    here.ter_set(fence, ter_id("t_chainfence"));
    here.build_map_cache(0);
    auto& saw = who.i_add(item::spawn("hacksaw"));
    auto& cutter = who.i_add(item::spawn("boltcutters"));
    auto& torch = who.i_add(item::spawn("oxy_torch"));
    torch.ammo_set(torch.ammo_default(), 240);
    const auto sawing = [&] {
        return std::make_unique<player_activity>(
            std::make_unique<hacksaw_activity_actor>(bars, safe_reference<item>(saw)));
    };
    const auto bolting = [&] {
        return std::make_unique<player_activity>(
            std::make_unique<boltcutting_activity_actor>(fence, safe_reference<item>(cutter)));
    };
    const auto burning = [&] {
        return std::make_unique<player_activity>(
            std::make_unique<oxytorch_activity_actor>(bars, safe_reference<item>(torch)));
    };
    const auto partly = [&](const std::string& stage, auto make, const int turns) {
        who.assign_activity(make());
        show(stage + " started", who);
        work(who, turns);
        show(stage + " partly", who);
        capture(stage);
        who.cancel_activity();
        show(stage + " cancelled", who);
        who.assign_activity(make());
        show(stage + " resumed", who);
        who.cancel_activity();
        who.backlog.clear();
    };
    partly("hacksaw", sawing, 120);
    partly("boltcutting", bolting, 2);
    partly("oxytorch", burning, 4);
    std::cout << "MEASURE backlog torch charges " << torch.ammo_remaining() << std::endl;

    // Loot sorting between an unsorted zone and a zone to dump to. Far from the
    // source BN walks there first and keeps the activity aside; next to it, it moves items.
    auto& zones = zone_manager::get_manager();
    here.ter_set(bars, ter_id("t_floor"));
    here.ter_set(fence, ter_id("t_floor"));
    here.build_map_cache(0);
    const auto sort = [&](const std::string& stage, const point& source, const point& target) {
        while (!zones.get_zones().empty()) {
            REQUIRE(zones.remove(zones.get_zones().front().get()));
        }
        const auto from = at + source;
        const auto to = at + target;
        here.i_clear(from);
        here.i_clear(to);
        zones.add("unsorted", zone_type_id("LOOT_UNSORTED"), faction_id("your_followers"), false,
                  true, map_local_to_abs(here, from), map_local_to_abs(here, from));
        zones.add("dump", zone_type_id("LOOT_DUMP"), faction_id("your_followers"), false, true,
                  map_local_to_abs(here, to), map_local_to_abs(here, to));
        for (auto n = 0; n < 40; ++n) { here.add_item(from, item::spawn("brick")); }
        who.assign_activity(activity_id("ACT_MOVE_LOOT"));
        show(stage + " started", who);
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
        who.set_moves(0);
        std::cout << "MEASURE backlog " << stage << " after 1 turn unsorted "
                  << here.i_at(from).size() << " other " << here.i_at(to).size()
                  << " destination_activity " << text_of(who.get_destination_activity())
                  << std::endl;
        show(stage + " after 1 turn", who);
        capture(stage);
        who.cancel_activity();
        show(stage + " cancelled", who);
        who.clear_destination();
        who.backlog.clear();
    };
    sort("loot_walking", point(-2, -2), point(2, -2));
    sort("loot_sorting", point(-1, -1), point(1, -1));

    // A resident with work in progress and two interrupted activities.
    guy->assign_activity(training());
    guy->assign_activity(activity_id("ACT_WAIT"), to_moves<int>(30_minutes), 0);
    auto& npc_saw = guy->i_add(item::spawn("hacksaw"));
    const auto npc_bars = guy->bub_pos() + point_east;
    here.ter_set(npc_bars, ter_id("t_window_bars"));
    guy->assign_activity(std::make_unique<player_activity>(
        std::make_unique<hacksaw_activity_actor>(npc_bars, safe_reference<item>(npc_saw))));
    work(*guy, 30);
    show("resident", *guy);
    capture("resident");
    guy->cancel_activity();
    show("resident cancelled", *guy);
    guy->resume_backlog_activity();
    show("resident resume_backlog_activity", *guy);
}

} // namespace
#endif
