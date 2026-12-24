#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "game/bodypart.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units_temperature.h"
#    include "weather/weather.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto dump(const std::string& stage) -> void {
    auto& who = get_avatar();
    for (const auto& id : who.get_all_body_parts()) {
        const auto& part = who.get_part(id);
        WARN(
            stage << " " << id.id().str() << " temp_cur "
                  << units::to_legacy_bodypart_temp(part.get_temp_cur()) << " temp_conv "
                  << units::to_legacy_bodypart_temp(part.get_temp_conv()) << " frostbite "
                  << part.get_frostbite_timer() << " wetness " << part.get_wetness());
    }
}

/// Save the temperature, wetness and frostbite of each body part, so that CRT can import them.
/// The case gives every part its own values, saves at once and again after real updates of the
/// body temperature. BN stores a temperature as 27 degrees Celsius plus 0.002 degrees for each
/// unit, so 5000 is the normal 37 degrees.
TEST_CASE_METHOD(native_saves, "rusty_twilight_body_climate", "[.][crt_native_body_climate]") {
    prepare("CRT Climate");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    CHECK(units::to_legacy_bodypart_temp(37_c) == 5000);
    CHECK(units::to_legacy_bodypart_temp(34_c) == 3500);
    CHECK(units::to_legacy_bodypart_temp(28_c) == 500);
    dump("plain");
    capture("plain");

    auto index = 0;
    for (const auto& id : who.get_all_body_parts()) {
        auto& part = who.get_part(id);
        part.set_temp_cur(units::from_legacy_bodypart_temp(1000 + 500 * index));
        part.set_temp_conv(units::from_legacy_bodypart_temp(900 + 500 * index));
        part.set_frostbite_timer(100 * index);
        part.set_wetness(3 * index);
        ++index;
    }
    CHECK(index == 12);
    dump("set");
    capture("set");

    // One minute of the real update, in the order of game::do_turn.
    for (auto turn = 0; turn < 30; ++turn) {
        calendar::turn += 1_turns;
        who.update_bodytemp(get_map(), get_weather());
    }
    dump("half_minute");
    // BN does not update the temperature of the eyes.
    CHECK(
        units::to_legacy_bodypart_temp(who.get_part(bodypart_str_id("eyes").id()).get_temp_cur())
        == 1500);
    capture("half_minute");
    for (auto turn = 0; turn < 570; ++turn) {
        calendar::turn += 1_turns;
        who.update_bodytemp(get_map(), get_weather());
    }
    dump("ten_minutes");
    capture("ten_minutes");
}

} // namespace
#endif
