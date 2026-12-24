#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "computer.h"
#    include "coordinates.h"
#    include "json.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <iostream>
#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The form in which BN writes a console to a save.
auto written(const computer& console) -> std::string {
    auto out = std::ostringstream();
    auto json = JsonOut(out);
    console.serialize(json);
    return out.str();
}

/// Change the saved members that are named in `text` and keep the others.
auto patch(computer& console, const std::string& text) -> void {
    auto in = std::istringstream(text);
    auto reader = JsonIn(in);
    console.deserialize(reader);
}

/// BN has no setters for the alerts and the next attempt of a console, and a failed hack needs
/// its full screen menu. So the test saves them as computer_session leaves them: an alert count,
/// and a lock of 45 minutes (computer_session::activate_random_failure). One console holds every
/// command and every failure of computer.h, one is open, one has a security level, one is locked.
TEST_CASE_METHOD(native_saves, "rusty_twilight_consoles", "[.][crt_native_console]") {
    prepare("CRT Operator", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    const auto place =
        [&](const point& offset, const std::string& name, const int security) -> computer& {
        const auto p = origin + offset;
        here.ter_set(p, ter_id("t_console"));
        auto* const console = here.add_computer(p, name, security);
        REQUIRE(console != nullptr);
        return *console;
    };

    auto& all = place(point(-3, -3), "CRT Every Command", 0);
    for (auto i = 1; i < NUM_COMPUTER_ACTIONS; ++i) {
        const auto action = static_cast<computer_action>(i);
        all.add_option("Run " + io::enum_to_string(action), action, i % 3 == 0 ? 2 : 0);
    }
    for (auto i = 1; i < NUM_COMPUTER_FAILURES; ++i) {
        all.add_failure(static_cast<computer_failure_type>(i));
    }

    auto& open = place(point(-1, -3), "Jon's Computer", 0);
    open.add_option("View Research Logs", COMPACT_RESEARCH, 0);
    open.add_option("Unlock Doors", COMPACT_UNLOCK, 0);

    auto& secured = place(point(1, -3), "Lab Terminal Omega", 5);
    secured.add_option("Open Release Bays", COMPACT_RELEASE, 3);
    secured.add_option("Lock Doors", COMPACT_LOCK, 0);
    secured.add_failure(COMPFAIL_SECUBOTS);
    secured.add_failure(COMPFAIL_ALARM);
    secured.set_access_denied_msg(
        "ERROR!  Access denied!  Unauthorized access will be met with "
        "lethal force!");

    auto& locked = place(point(3, -3), "Tripped Terminal", 4);
    locked.add_option("Download Map Data", COMPACT_MAPS, 2);
    locked.add_failure(COMPFAIL_SHUTDOWN);

    const auto record = [&](const std::string& stage) {
        for (const auto* const console : {&all, &open, &secured, &locked}) {
            std::cout << "console " << stage << " | " << written(*console) << "\n";
        }
        capture(stage);
    };
    record("before");

    const auto retry = calendar::turn + 45_minutes;
    patch(locked, "{\"alerts\":1,\"next_attempt\":" + std::to_string(to_turn<int>(retry)) + "}");
    patch(open, "{\"alerts\":2}");
    CHECK(written(locked).find("\"alerts\":1") != std::string::npos);
    CHECK(written(locked).find("Download Map Data") != std::string::npos);
    std::cout << "console turn " << to_turn<int>(calendar::turn) << " next_attempt "
              << to_turn<int>(retry) << "\n";
    record("tripped");
}

} // namespace
#endif
