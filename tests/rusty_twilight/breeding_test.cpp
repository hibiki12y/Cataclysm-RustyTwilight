#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "flag.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "map/mapbuffer.h"
#    include "map/submap.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "options.h"
#    include "rng.h"
#    include "type_id.h"

#    include <algorithm>
#    include <set>
#    include <sstream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// BN keeps the date of the next offspring private, so read it from the saved form.
auto next_birth(const monster& m) -> int {
    auto out = std::ostringstream{};
    auto jsout = JsonOut(out);
    m.serialize(jsout);
    auto in = std::istringstream(out.str());
    auto jsin = JsonIn(in);
    const auto data = jsin.get_object();
    data.allow_omitted_members();
    // BN writes null while the animal has no date yet.
    return data.has_int("baby_timer") ? data.get_int("baby_timer") : -1;
}

/// The first draw of try_reproduce decides whether this animal is a female today.
auto seed_for(const bool female) -> unsigned {
    for (auto seed = 1U;; ++seed) {
        const auto roll = rng_scope{seed};
        if (one_in(2) == female) { return seed; }
    }
}

auto eggs_at(const tripoint_bub_ms& p) -> std::string {
    auto out = std::ostringstream{};
    for (const auto* const it : get_map().i_at(p)) {
        out << "[" << it->typeId().str() << " x" << it->charges << " bday "
            << to_turn<int>(it->birthday()) << " friendly " << it->has_flag(flag_SPAWN_FRIENDLY)
            << "]";
    }
    return out.str();
}

/// Offspring of mammals wait as spawn points of the submap until BN materializes them.
auto spawn_points(const tripoint_bub_ms& center) -> std::string {
    auto& here = get_map();
    auto seen = std::set<const submap*>{};
    auto out = std::ostringstream{};
    for (const auto& p : here.points_in_radius(center, 24)) {
        const auto* const sm = here.get_mapbuffer().lookup_submap_in_memory(
            project_to<coords::sm>(map_local_to_abs(here, p)));
        if (sm == nullptr || !seen.insert(sm).second) { continue; }
        for (const auto& s : sm->spawns) {
            out << "[" << s.type.str() << " x" << s.count << " friendly " << s.is_friendly() << "]";
        }
    }
    return out.str();
}

/// Call the real BN reproduction on animals whose date has come, and save the eggs and the
/// waiting offspring. The first call only sets the date. A female gets offspring in the first
/// period for sure, and in period k of one long absence with a chance of 1 in 2k - 1. Seeds
/// are chosen by the first draw, so the sex is known.
TEST_CASE_METHOD(native_saves, "rusty_twilight_breeding", "[.][crt_native_breeding]") {
    prepare("CRT Breeder", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto at = get_avatar().bub_pos();
    const auto start = calendar::turn;
    REQUIRE(get_option<int>("ANIMAL_LIFE_CYCLE_SCALING") == 0);
    WARN(
        "start turn " << to_turn<int>(start) << " season days "
                      << to_days<int>(calendar::season_length()) << " season ratio "
                      << calendar::season_ratio());

    const auto place = [&](const std::string& id, const point& offset) -> monster& {
        auto* const m = g->place_critter_at(mtype_id(id), at + offset);
        REQUIRE(m != nullptr);
        REQUIRE(m->type->baby_timer);
        m->no_extra_death_drops = true;
        m->set_moves(0);
        return *m;
    };
    auto& hen = place("mon_chicken", point(2, 0));
    auto& pet_hen = place("mon_chicken", point(-2, 0));
    auto& grouse = place("mon_grouse", point(0, 2));
    auto& dog = place("mon_dog", point(0, -2));
    auto& pet_dog = place("mon_dog", point(2, 2));
    auto& pup = place("mon_dog_pup", point(-2, 2));
    auto& cow = place("mon_cow", point(-2, -2));
    auto& old_hen = place("mon_chicken", point(3, -3));
    pet_hen.make_pet();
    pet_dog.make_pet();
    const auto all = std::vector<monster*>{&hen, &pet_hen, &grouse,  &dog,
                                           &pet_dog, &pup,  &cow,    &old_hen};
    const auto female = seed_for(true);
    const auto male = seed_for(false);
    for (auto* const m : all) {
        const auto roll = rng_scope{female};
        REQUIRE(next_birth(*m) == -1);
        m->try_reproduce();
        WARN(
            "first call " << m->type->id.str() << " baby_timer " << next_birth(*m) << " = start + "
                          << (next_birth(*m) - to_turn<int>(start)) / 86400 << " days, max babies "
                          << m->type->baby_count);
        CHECK(here.i_at(m->bub_pos()).empty());
    }
    CHECK(spawn_points(at).empty());
    capture("breeding_fresh");

    // Each animal in order of its date, half a day after it.
    auto order = std::vector<monster*>{&hen, &pet_hen, &grouse, &dog, &pet_dog, &pup, &cow};
    std::ranges::stable_sort(order, {}, [](const monster* m) { return next_birth(*m); });
    for (auto* const m : order) {
        const auto due = next_birth(*m);
        calendar::turn = time_point::from_turn(due) + 12_hours;
        const auto before = spawn_points(at);
        {
            const auto roll = rng_scope{female};
            m->try_reproduce();
        }
        WARN(
            "born " << m->type->id.str() << " pet " << m->is_pet() << " due " << due << " season "
                    << static_cast<int>(season_of_year(time_point::from_turn(due))) << " called at "
                    << to_turn<int>(calendar::turn) << " next " << next_birth(*m) << " eggs "
                    << eggs_at(m->bub_pos()) << " spawns before " << before << " after "
                    << spawn_points(at));
    }
    // A pup has NO_BREED, although it inherits the reproduction of its parent.
    CHECK(pup.has_flag(MF_NO_BREED));
    CHECK(here.i_at(pup.bub_pos()).empty());

    // Ten periods of one absence at once.
    const auto first = next_birth(old_hen);
    const auto period = 5 * 86400;
    calendar::turn = time_point::from_turn(first + 9 * period) + 1_turns;
    const auto long_due = first;
    {
        const auto roll = rng_scope{female};
        old_hen.try_reproduce();
    }
    WARN(
        "absence female seed " << female << " due " << long_due << " called at "
                               << to_turn<int>(calendar::turn) << " next " << next_birth(old_hen)
                               << " eggs " << eggs_at(old_hen.bub_pos()));
    CHECK(next_birth(old_hen) == first + 10 * period);
    capture("breeding_born");

    // A male gets nothing, but its date still moves past the present.
    {
        const auto due = next_birth(pet_hen);
        calendar::turn = std::max(calendar::turn, time_point::from_turn(due) + 1_turns);
        const auto eggs = eggs_at(pet_hen.bub_pos());
        const auto roll = rng_scope{male};
        pet_hen.try_reproduce();
        CHECK(eggs_at(pet_hen.bub_pos()) == eggs);
        CHECK(next_birth(pet_hen) > to_turn<int>(calendar::turn));
        WARN("male next " << next_birth(pet_hen) << " at " << to_turn<int>(calendar::turn));
    }
    {
        const auto roll = rng_scope{female};
        here.spawn_monsters(true);
    }
    for (const monster& m : g->all_monsters()) {
        WARN(
            "spawned " << m.type->id.str() << " pet " << m.is_pet() << " friendly " << m.friendly
                       << " at " << (m.bub_pos() - at).x() << "," << (m.bub_pos() - at).y()
                       << " baby_timer " << next_birth(m));
    }
    CHECK(spawn_points(at).empty());
    capture("breeding_spawned");

    // The same absence for a dog. Its offspring are spawn points, which do not rot like the
    // eggs of the hen above, so every litter of the ten periods stays in the save.
    auto& old_dog = place("mon_dog", point(-3, 3));
    {
        const auto roll = rng_scope{female};
        old_dog.try_reproduce();
    }
    const auto dog_first = next_birth(old_dog);
    const auto dog_period = 579 * 86400;
    calendar::turn = time_point::from_turn(dog_first + 9 * dog_period) + 1_turns;
    {
        const auto roll = rng_scope{female};
        old_dog.try_reproduce();
    }
    CHECK(next_birth(old_dog) == dog_first + 10 * dog_period);
    WARN(
        "dog absence due " << dog_first << " called at " << to_turn<int>(calendar::turn) << " next "
                           << next_birth(old_dog) << " spawns " << spawn_points(at));
    capture("breeding_absence");
}

} // namespace
#endif
