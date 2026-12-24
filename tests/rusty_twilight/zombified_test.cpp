#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "cata_utility.h"
#    include "coordinates.h"
#    include "fire.h"
#    include "flag.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// One body on its own tile and the state that the test gives it.
struct turning_sample {
    std::string name;
    std::string kind = "mon_feral_human_pipe";
    point offset;
    time_duration age = 5_hours;
    time_duration rot = 0_turns;
    int burnt = 0;
    const flag_id* flag = nullptr;
};

/// Print what a body is now, so that the CRT work can be written against it.
auto report_body(const std::string& stage, const turning_sample& row, const tripoint_bub_ms& p)
    -> void {
    const auto stack = get_map().i_at(p);
    std::cout << "zombified " << stage << " | " << row.name << " | ";
    if (stack.empty()) {
        auto* const m = g->critter_at<monster>(p);
        if (m == nullptr) {
            std::cout << "nothing\n";
        } else {
            std::cout << "monster " << m->type->id.str() << " hp " << m->get_hp() << " speed "
                      << m->get_speed_base() << "\n";
        }
        return;
    }
    auto& body = **stack.begin();
    std::cout << "body " << body.get_mtype()->id.str() << " age_s "
              << to_turns<int>(calendar::turn - body.birthday()) << " rot_s "
              << to_turns<int>(body.get_rot()) << " damage " << body.damage() << " burnt "
              << body.burnt << " pulped " << body.has_flag(flag_PULPED) << " dressed "
              << body.has_flag(flag_FIELD_DRESS) << "\n";
}

/// Rot and fire change the species of a body (item::process_corpse, item::burn). A rotten
/// feral human becomes a zombie body, which fire turns into a scorched one. A fresh body and
/// a pulped one do not turn by rot, fire turns a pulped body all the same, and a feral body
/// that has burnt 747 of 750 is used up by one more second of a strong fire.
TEST_CASE_METHOD(native_saves, "rusty_twilight_zombified", "[.][crt_native_zombified]") {
    prepare("CRT Undertaker", point(8, 8));
    // Rot is random for an item from before the cataclysm, so start some days after it.
    const auto start = to_days<int>(calendar::start_of_cataclysm - calendar::turn_zero);
    const auto noon = calendar::turn_zero + 1_days * (start + 3) + 12_hours;
    set_time(noon);
    use_real_mapgen();
    const auto started = restore_on_out_of_scope<bool>(g->new_game);
    g->new_game = false;
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    for (const auto& p : here.points_in_radius(origin, 12)) {
        if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
    const auto day = 24_hours + 1_seconds;
    const auto cases = std::array{
        turning_sample{.name = "chain", .offset = point(-3, -3), .rot = day, .burnt = 54},
        turning_sample{
            .name = "twin", .offset = point(-1, -3), .rot = day, .burnt = 54, .flag = &flag_PULPED},
        turning_sample{.name = "fresh", .offset = point(1, -3), .rot = 23_hours},
        turning_sample{.name = "rotten", .offset = point(3, -3), .age = 30_hours, .rot = day},
        turning_sample{
            .name = "dressed",
            .offset = point(-3, 3),
            .age = 30_hours,
            .rot = 30_hours,
            .flag = &flag_FIELD_DRESS},
        turning_sample{
            .name = "pulped and singed",
            .kind = "mon_zombie",
            .offset = point(-1, 3),
            .burnt = 80,
            .flag = &flag_PULPED},
        turning_sample{.name = "used up", .offset = point(1, 3), .burnt = 747}};
    const auto roll = rng_scope{2654435761U};
    const auto at = [&](const turning_sample& row) { return origin + row.offset; };
    const auto body = [&](const turning_sample& row) -> item& {
        const auto stack = here.i_at(at(row));
        REQUIRE(stack.size() == 1);
        REQUIRE((*stack.begin())->is_corpse());
        return **stack.begin();
    };
    for (const auto& row : cases) {
        CAPTURE(row.name);
        calendar::turn = noon - row.age;
        auto* const m = g->place_critter_at(mtype_id(row.kind), at(row));
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        m->set_moves(0);
        m->set_hp(0);
        m->die(&who);
        g->cleanup_dead();
        body(row).unset_flag(flag_REVIVE_SPECIAL);
    }
    set_time(noon);
    clear_fields(0);
    for (const auto& row : cases) {
        auto& it = body(row);
        static_cast<void>(it.get_rot());
        it.set_rot(row.rot);
        it.burnt = row.burnt;
        if (row.flag != nullptr) { it.set_flag(*row.flag); }
    }
    const auto record = [&](const std::string& stage) {
        for (const auto& row : cases) {
            const auto stack = here.i_at(at(row));
            if (!stack.empty()) { static_cast<void>((*stack.begin())->get_rot()); }
            report_body(stage, row, at(row));
        }
        capture(stage);
    };
    record("before");

    const auto look = [&]() {
        calendar::turn += 601_turns;
        here.process_items();
    };
    look();
    const auto kind = [&](const turning_sample& row) { return body(row).get_mtype()->id.str(); };
    CHECK(kind(cases[0]) == "mon_zombie");
    CHECK(kind(cases[1]) == "mon_feral_human_pipe");
    CHECK(kind(cases[2]) == "mon_feral_human_pipe");
    CHECK(kind(cases[3]) == "mon_zombie");
    CHECK(kind(cases[4]) == "mon_zombie");
    CHECK(body(cases[0]).birthday() == noon - cases[0].age);
    CHECK(body(cases[0]).burnt == 54);
    record("turned");

    auto& chain = body(cases[0]);
    const auto rot_before_fire = chain.get_rot();
    for (auto second = 1; second <= 9; ++second) {
        auto strong = fire_data(3);
        CHECK_FALSE(chain.burn(strong));
        std::cout << "zombified burn second " << second << " species "
                  << chain.get_mtype()->id.str() << " burnt " << chain.burnt << "\n";
        CHECK(chain.get_mtype()->id.str() == (second < 9 ? "mon_zombie" : "mon_zombie_scorched"));
        if (second == 8) { CHECK(chain.burnt == 78); }
    }
    CHECK(chain.burnt == 0);
    CHECK(chain.birthday() == calendar::turn);
    CHECK(chain.get_rot() == rot_before_fire);
    {
        auto strong = fire_data(3);
        auto& singed = body(cases[5]);
        CHECK_FALSE(singed.burn(strong));
        CHECK(singed.get_mtype()->id.str() == "mon_zombie_scorched");
        CHECK(singed.has_flag(flag_PULPED));
    }
    {
        auto strong = fire_data(3);
        CHECK(body(cases[6]).burn(strong));
        here.i_clear(at(cases[6]));
    }
    record("burnt");

    for (auto n = 0; n < 3; ++n) { look(); }
    set_time(calendar::turn);
    record("risen");
    CHECK(g->critter_at<monster>(at(cases[3])) != nullptr);
    CHECK(g->critter_at<monster>(at(cases[4])) == nullptr);
    CHECK(kind(cases[2]) == "mon_feral_human_pipe");
}

} // namespace
#endif
