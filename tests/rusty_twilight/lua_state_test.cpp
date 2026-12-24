#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "native_saves.h"

#    include <array>
#    include <cmath>
#    include <cstdio>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Lua writes a number into a variable with "%.14g".
auto lua_number(const double value) -> std::string {
    auto text = std::array<char, 32>{};
    std::snprintf(text.data(), text.size(), "%.14g", value);
    return text.data();
}

/// The RPG system mod after 30 XP: level 2 with one stat point and one trait slot, kept as
/// character variables, and a normal variable of another mod. The dialogue variable is not part
/// of the state. Save once, so the importer finds `lua_state.json` and the avatar values.
/// Run this test with --mods=rpg_system.
TEST_CASE_METHOD(native_saves, "rusty_twilight_lua_state", "[.][crt_native_lua_state]") {
    prepare("CRT Lua State");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto level = 2;
    const auto experience = 30.0;
    who.set_value("rpg_level", std::to_string(level));
    who.set_value("rpg_exp", lua_number(experience));
    who.set_value("rpg_stat_points", std::to_string(level / 2));
    who.set_value("rpg_max_traits", std::to_string(1 + level / 5));
    who.set_value("rpg_num_traits", "0");
    who.set_value("rpg_level_scaling", "100");
    for (const auto* const stat : {"str", "dex", "int", "per"}) {
        who.set_value(std::string("rpg_assigned_") + stat, "0");
    }
    who.set_value("rpg_xp_to_next_level", lua_number(2.2387 * std::pow(level + 1, 3.65)));
    who.set_value("npctalk_var_crt_lua_state_dialogue", "yes");
    who.set_value("crt_lua_state_other", "kept");
    CHECK(who.get_value("rpg_level") == "2");
    capture("lua_state");
}

} // namespace
#endif
