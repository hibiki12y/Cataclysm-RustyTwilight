#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game/bodypart.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

struct dormant {
    std::string id;
    std::string part;
    int turns;
    int intensity;
};

/// The survivor carries effects for which CRT has no behaviour: timed ones and permanent ones,
/// some on a body part and some with an intensity. Let BN process them turn by turn and save
/// three times, so CRT can check what it keeps, when an effect ends and what stays.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_survivor_effects", "[.][crt_native_survivor_effects]") {
    prepare("CRT Dormant", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto rows = std::vector<dormant>{
        {.id = "hallu", .part = "num_bp", .turns = 30, .intensity = 1},
        {.id = "took_flumed", .part = "num_bp", .turns = 600, .intensity = 1},
        {.id = "took_prozac", .part = "num_bp", .turns = 60, .intensity = 1},
        {.id = "attention", .part = "num_bp", .turns = 3600, .intensity = 3},
        {.id = "disinfected", .part = "torso", .turns = 3600, .intensity = 1},
        {.id = "grabbed", .part = "arm_l", .turns = 40, .intensity = 2},
        {.id = "lying_down", .part = "num_bp", .turns = 1, .intensity = 1},
        {.id = "sleep_deprived", .part = "num_bp", .turns = 960, .intensity = 1},
        {.id = "dermatik", .part = "torso", .turns = 1, .intensity = 1},
        {.id = "beartrap", .part = "leg_l", .turns = 1, .intensity = 1}};
    const auto part_of = [](const dormant& row) {
        return row.part == "num_bp" ? bodypart_str_id::NULL_ID() : bodypart_str_id(row.part);
    };
    const auto report = [&](const std::string& stage) {
        for (const auto& row : rows) {
            const auto id = efftype_id(row.id);
            const auto bp = part_of(row);
            if (!who.has_effect(id, bp)) {
                WARN(stage << " " << row.id << " " << row.part << " gone");
                continue;
            }
            const auto& e = who.get_effect(id, bp);
            WARN(
                stage << " " << row.id << " " << row.part << " turns "
                      << to_turns<int>(e.get_duration()) << " intensity " << e.get_intensity()
                      << " permanent " << e.is_permanent());
        }
    };
    for (const auto& row : rows) {
        CAPTURE(row.id);
        who.add_effect(
            efftype_id(row.id), time_duration::from_turns(row.turns), part_of(row), row.intensity);
        CHECK(who.has_effect(efftype_id(row.id), part_of(row)));
    }
    report("applied");
    capture("dormant_applied");

    const auto roll = rng_scope{2654435761U};
    auto passed = 0;
    auto present = std::vector<bool>(rows.size(), true);
    const auto pass_to = [&](const int turns) {
        while (passed < turns) {
            calendar::turn += 1_turns;
            ++passed;
            who.process_effects();
            for (auto i = size_t{0}; i < rows.size(); ++i) {
                if (present[i] && !who.has_effect(efftype_id(rows[i].id), part_of(rows[i]))) {
                    present[i] = false;
                    WARN(rows[i].id << " removed by process_effects call " << passed);
                }
            }
        }
    };
    pass_to(10);
    report("after10");
    capture("dormant_10");
    pass_to(100);
    report("after100");
    capture("dormant_100");
}

} // namespace
#endif
