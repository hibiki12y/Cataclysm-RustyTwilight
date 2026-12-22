#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "activity_handlers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "cata_utility.h"
#    include "coordinates.h"
#    include "flag.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A body on the ground and what BN makes of it in the next half hour.
struct body_sample {
    std::string name;
    std::string kind = "mon_zombie";
    point offset;
    time_duration age = 0_turns;
    /// Health at death. Each point below zero damages the body.
    int health = 0;
    int damage = 0;
    const flag_id* flag = nullptr;
    bool pulp = false;
    /// BN also marks a body as pulped when the killing blow damages it completely.
    bool pulped = false;
    bool can_revive = false;
    /// Health and speed of the zombie that stands up, or zero when the body stays.
    int risen = 0;
};

/// The only item on a tile, which must be a body.
auto body_at(const tripoint_bub_ms& p) -> item& {
    const auto stack = get_map().i_at(p);
    REQUIRE(stack.size() == 1);
    auto* const body = *stack.begin();
    REQUIRE(body->is_corpse());
    return *body;
}

/// Smash the bodies on a tile with the activity that the smash command starts.
auto pulp_bodies(const tripoint_bub_ms& p) -> void {
    auto& who = get_avatar();
    auto pulp = player_activity(activity_id("ACT_PULP"), calendar::INDEFINITELY_LONG, 0);
    pulp.placement = bub_to_abs(p);
    for (auto turn = 0; turn < 500 && !pulp.complete(); ++turn) {
        who.set_moves(100);
        who.set_stamina(who.get_stamina_max());
        activity_handlers::pulp_do_turn(&pulp, &who);
    }
    REQUIRE(pulp.complete());
}

/// Kill a dog and eight zombies at different times, so that one save holds an ordinary body, a
/// pulped one, bodies just before they stand up and bodies that something else keeps down. Then
/// let BN process every item for half an hour. Only the two bodies that are due stand up. The
/// others keep their kind, birthday, damage and flags.
///
/// The ages avoid the dice of item::ready_to_revive. A body has a chance to stand up from 6 hours
/// and always does from 12 hours. Any damage below 1334 halves its age, so such a body needs 24
/// hours. A body with REVIVE_SPECIAL waits until the survivor is within 3 tiles. BN picks that
/// flag for one body in 20, so the test sets it by hand. A due body still fails one check in 251,
/// and three checks with a pinned seed make up for that.
TEST_CASE_METHOD(native_saves, "rusty_twilight_corpses", "[.][crt_native_corpses]") {
    prepare("CRT Mortician", point(8, 8));
    // Rot is random for an item from before the cataclysm, so start some days after it.
    const auto start = to_days<int>(calendar::start_of_cataclysm - calendar::turn_zero);
    const auto noon = calendar::turn_zero + 1_days * (start + 3) + 12_hours;
    set_time(noon);
    use_real_mapgen();
    // The test program looks like a game that has not started, and BN then raises no bodies.
    const auto started = restore_on_out_of_scope<bool>(g->new_game);
    g->new_game = false;
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto yard = here.points_in_radius(origin, 12);
    for (const auto& p : yard) {
        if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
    const auto cases = std::array{
        body_sample{.name = "ordinary", .kind = "mon_dog", .offset = point(-3, -3), .age = 13_hours},
        body_sample{.name = "fresh", .offset = point(-1, -3), .age = 1_hours, .can_revive = true},
        body_sample{
            .name = "due",
            .offset = point(1, -3),
            .age = 12_hours - 5_minutes,
            .can_revive = true,
            .risen = 56},
        body_sample{
            .name = "damaged and due",
            .offset = point(3, -3),
            .age = 24_hours - 5_minutes,
            .health = -32,
            .damage = 1000,
            .can_revive = true,
            .risen = 28},
        body_sample{
            .name = "damaged",
            .offset = point(-3, 3),
            .age = 11_hours,
            .health = -32,
            .damage = 1000,
            .can_revive = true},
        body_sample{
            .name = "pulped",
            .offset = point(-1, 3),
            .age = 13_hours,
            .damage = 4000,
            .pulp = true,
            .pulped = true},
        body_sample{
            .name = "crushed by the killing blow",
            .offset = point(1, 3),
            .age = 13_hours,
            .health = -140,
            .damage = 4000,
            .pulped = true},
        body_sample{
            .name = "field dressed",
            .offset = point(3, 3),
            .age = 13_hours,
            .flag = &flag_FIELD_DRESS},
        body_sample{
            .name = "waits for the survivor",
            .offset = point(9, 0),
            .age = 13_hours,
            .flag = &flag_REVIVE_SPECIAL,
            .can_revive = true}};
    const auto roll = rng_scope{2654435761U};
    for (const auto& row : cases) {
        CAPTURE(row.name);
        const auto p = origin + row.offset;
        calendar::turn = noon - row.age;
        auto* const m = g->place_critter_at(mtype_id(row.kind), p);
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        m->set_moves(0);
        m->set_hp(row.health);
        m->die(&who);
        g->cleanup_dead();
        REQUIRE(g->critter_at<monster>(p) == nullptr);
        auto& body = body_at(p);
        body.unset_flag(flag_REVIVE_SPECIAL);
        if (row.flag != nullptr) { body.set_flag(*row.flag); }
    }
    set_time(noon);
    for (const auto& row : cases) {
        if (row.pulp) { pulp_bodies(origin + row.offset); }
    }
    clear_fields(0);

    const auto check_body = [&](const body_sample& row) {
        const auto& body = body_at(origin + row.offset);
        CHECK(body.typeId() == itype_id("corpse"));
        CHECK(body.get_mtype()->id == mtype_id(row.kind));
        CHECK(body.birthday() == noon - row.age);
        CHECK(body.damage() == row.damage);
        CHECK(body.is_active());
        CHECK(body.has_flag(flag_PULPED) == row.pulped);
        CHECK(body.has_flag(flag_FIELD_DRESS) == (row.flag == &flag_FIELD_DRESS));
        CHECK(body.has_flag(flag_REVIVE_SPECIAL) == (row.flag == &flag_REVIVE_SPECIAL));
        CHECK(body.can_revive() == row.can_revive);
    };
    auto rot = std::vector<time_duration>{};
    for (const auto& row : cases) {
        CAPTURE(row.name);
        check_body(row);
        // Rot depends on the weather and not on the age alone. Reading it brings it up to date.
        // The pulped body gets more rot than its age allows, to keep the two values apart.
        auto& body = body_at(origin + row.offset);
        static_cast<void>(body.get_rot());
        if (row.pulp) { body.set_rot(3_days); }
        rot.push_back(body.get_rot());
        CHECK_FALSE(body.has_rotten_away());
    }
    capture("before");

    // BN checks each body once in 601 turns.
    for (auto check = 0; check < 3; ++check) {
        calendar::turn += 601_turns;
        here.process_items();
    }
    set_time(calendar::turn);
    for (auto i = size_t{0}; i < cases.size(); ++i) {
        const auto& row = cases[i];
        CAPTURE(row.name);
        const auto p = origin + row.offset;
        const auto* const m = g->critter_at<monster>(p);
        if (row.risen == 0) {
            CHECK(m == nullptr);
            check_body(row);
            CHECK(body_at(p).get_rot() >= rot[i]);
            continue;
        }
        CHECK(here.i_at(p).empty());
        REQUIRE(m != nullptr);
        CHECK(m->type->id == mtype_id(row.kind));
        CHECK(m->get_hp() == row.risen);
        CHECK(m->get_speed_base() == row.risen);
        CHECK(m->has_effect(efftype_id("downed")));
    }
    // No body stands up twice, and none leaves a second item behind.
    auto bodies = 0;
    auto monsters = 0;
    for (const auto& p : yard) {
        bodies += static_cast<int>(here.i_at(p).size());
        monsters += g->critter_at<monster>(p) != nullptr;
    }
    CHECK(monsters == std::ranges::count_if(cases, [](const auto& row) { return row.risen > 0; }));
    CHECK(bodies == std::ranges::count(cases, 0, &body_sample::risen));
    capture("after");
}

} // namespace
#endif
