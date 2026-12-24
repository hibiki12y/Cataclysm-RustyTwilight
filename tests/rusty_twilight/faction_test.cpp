#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "faction.h"
#    include "game.h"
#    include "json.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Write one faction as BN stores it in master.gsav.
auto dump(const std::string& when, const std::string& id) -> std::string {
    auto* const fac = g->faction_manager_ptr->get(faction_id(id));
    REQUIRE(fac != nullptr);
    auto out = std::ostringstream{};
    auto json = JsonOut(out);
    fac->serialize(json);
    WARN(when << " " << out.str());
    return out.str();
}

/// Change the food supply and the relations of factions, among them a relation to a faction that
/// no data defines, and save. CRT must keep food_supply and relations through import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_faction", "[.][crt_native_faction]") {
    prepare("CRT Factions");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& factions = *g->faction_manager_ptr;
    for (const auto* id : {"your_followers", "free_merchants", "old_guard"}) { dump("start", id); }
    capture("start");

    auto* const merchants = factions.get(faction_id("free_merchants"));
    auto* const guard = factions.get(faction_id("old_guard"));
    REQUIRE(merchants != nullptr);
    REQUIRE(guard != nullptr);
    merchants->food_supply = 4321;
    guard->food_supply = -7;
    // Turn one relation around, and clear all flags of another one.
    merchants->relations["old_guard"].reset();
    merchants->relations["old_guard"].set(npc_factions::kill_on_sight);
    merchants->relations["free_merchants"].reset();
    guard->relations["crt_missing_faction"].set(npc_factions::kill_on_sight);
    guard->relations["crt_missing_faction"].set(npc_factions::knows_your_voice);

    const auto written = dump("changed", "free_merchants");
    dump("changed", "old_guard");
    auto in = std::istringstream(written);
    auto jsin = JsonIn(in);
    auto copy = faction{};
    copy.deserialize(jsin);
    CHECK(copy.food_supply == 4321);
    CHECK(copy.relations == merchants->relations);
    CHECK(guard->has_relationship(faction_id("crt_missing_faction"), npc_factions::kill_on_sight));
    for (const auto& [id, fac] : factions.all()) {
        WARN("faction " << id.str() << " food_supply " << fac.food_supply << " relations "
                        << fac.relations.size() << " likes_u " << fac.likes_u << " respects_u "
                        << fac.respects_u);
    }
    capture("changed");
}

} // namespace
#endif
