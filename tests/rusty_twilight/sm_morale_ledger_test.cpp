#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "int_id.h"
#    include "itype.h"
#    include "math/rng_scope.h"
#    include "morale_types.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "utils/string_id.h"

#    include <algorithm>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The arguments of one Character::add_morale call. An item gives the entry its own line, so
/// two foods of the same type do not stack. A duration of 0 makes a permanent type permanent.
struct feeling {
    std::string type;
    std::string item = {};
    int bonus = 0;
    int most = 0;
    time_duration lasts = 6_hours;
    time_duration fades = 3_hours;
    bool capped = false;
};

/// The bonus that BN shows for a type after decay, before the personality of the survivor.
struct reading {
    std::string type;
    int bonus = 0;
};

auto feel(const feeling& f) -> void {
    REQUIRE(morale_type(f.type).is_valid());
    const auto* const about = f.item.empty() ? nullptr : &itype_id(f.item).obj();
    get_avatar()
        .add_morale(morale_type(f.type), f.bonus, f.most, f.lasts, f.fades, f.capped, about);
}

/// Character::process_turn updates morale once per minute. Do only that, so that hunger,
/// weather and sleep cannot add entries of their own.
auto pass_minutes(const int minutes) -> void {
    for (auto n = 0; n < minutes; ++n) {
        calendar::turn += 1_minutes;
        get_avatar().update_morale();
    }
}

auto check_readings(const std::vector<reading>& expected) -> void {
    const auto& who = get_avatar();
    for (const auto& r : expected) {
        CAPTURE(r.type);
        CHECK(who.has_morale(morale_type(r.type)));
        CHECK(who.get_morale(morale_type(r.type)) == r.bonus);
    }
}

/// Follow nine entries with the times that BN itself uses until the last one ends after two days.
/// A bonus is constant up to its decay start, then falls on a logistic curve and loses its
/// fraction. An entry that has faded to 0 stays in the list until its duration ends.
auto fading(const native_saves& saves) -> void {
    auto& who = get_avatar();
    who.clear_morale();
    CHECK(who.get_morale_level() == 0);
    saves.capture("fade_none");
    const auto entries = std::vector<feeling>{
        {.type = "morale_food_good",
         .item = "cookies",
         .bonus = 12,
         .most = 36,
         .lasts = 2_hours,
         .fades = 1_hours},
        {.type = "morale_food_good",
         .item = "coffee",
         .bonus = 9,
         .most = 36,
         .lasts = 1_hours,
         .fades = 30_minutes},
        {.type = "morale_food_bad",
         .item = "fungicide",
         .bonus = -15,
         .most = -90,
         .lasts = 12_hours,
         .fades = 6_hours},
        {.type = "morale_book",
         .item = "novel_scifi",
         .bonus = 15,
         .most = 45,
         .lasts = 1_hours,
         .fades = 30_minutes,
         .capped = true},
        {.type = "morale_chat", .bonus = 8, .most = 10, .lasts = 200_minutes, .fades = 150_seconds},
        {.type = "morale_killed_innocent", .bonus = -100, .lasts = 2_days, .fades = 3_hours},
        {.type = "morale_haircut", .bonus = 5, .most = 5, .lasts = 12_hours, .fades = 3_minutes},
        {.type = "morale_vomited",
         .bonus = -20,
         .most = -40,
         .lasts = 90_minutes,
         .fades = 45_minutes},
        {.type = "morale_gravedigger",
         .bonus = -50,
         .most = -100,
         .lasts = 48_hours,
         .fades = 12_hours}};
    for (const auto& f : entries) { feel(f); }
    struct sample {
        int minute;
        int level;
        std::vector<reading> left;
        std::vector<std::string> ended = {};
    };
    // get_morale reads the first entry of a type, so morale_food_good is the cookies here.
    // The level also contains the coffee.
    const auto samples = std::vector<sample>{
        {.minute = 0,
         .level = -91,
         .left =
             {{.type = "morale_food_good", .bonus = 12},
              {.type = "morale_food_bad", .bonus = -15},
              {.type = "morale_book", .bonus = 15},
              {.type = "morale_chat", .bonus = 8},
              {.type = "morale_killed_innocent", .bonus = -100},
              {.type = "morale_haircut", .bonus = 5},
              {.type = "morale_vomited", .bonus = -20},
              {.type = "morale_gravedigger", .bonus = -50}}},
        {.minute = 50,
         .level = -99,
         .left =
             {{.type = "morale_food_good", .bonus = 12},
              {.type = "morale_food_bad", .bonus = -15},
              {.type = "morale_book", .bonus = 2},
              {.type = "morale_chat", .bonus = 7},
              {.type = "morale_haircut", .bonus = 4},
              {.type = "morale_vomited", .bonus = -19}}},
        {.minute = 70,
         .level = -99,
         .left = {{.type = "morale_food_good", .bonus = 11},
                  {.type = "morale_chat", .bonus = 6},
                  {.type = "morale_vomited", .bonus = -7}},
         .ended = {"morale_book"}},
        {.minute = 100,
         .level = -106,
         .left = {{.type = "morale_food_good", .bonus = 2},
                  {.type = "morale_chat", .bonus = 4},
                  {.type = "morale_killed_innocent", .bonus = -100}},
         .ended = {"morale_vomited"}},
        {.minute = 240,
         .level = -107,
         .left = {{.type = "morale_food_bad", .bonus = -15},
                  {.type = "morale_killed_innocent", .bonus = -99},
                  {.type = "morale_haircut", .bonus = 4}},
         .ended = {"morale_food_good", "morale_chat"}},
        {.minute = 600,
         .level = -107,
         .left =
             {{.type = "morale_food_bad", .bonus = -2},
              {.type = "morale_killed_innocent", .bonus = -95},
              {.type = "morale_haircut", .bonus = 0},
              {.type = "morale_gravedigger", .bonus = -50}}},
        {.minute = 1080,
         .level = -92,
         .left = {{.type = "morale_killed_innocent", .bonus = -80},
                  {.type = "morale_gravedigger", .bonus = -47}},
         .ended = {"morale_food_bad", "morale_haircut"}},
        {.minute = 1920,
         .level = -29,
         .left = {{.type = "morale_killed_innocent", .bonus = -22},
                  {.type = "morale_gravedigger", .bonus = -19}}},
        {.minute = 2879,
         .level = 0,
         .left = {{.type = "morale_killed_innocent", .bonus = 0},
                  {.type = "morale_gravedigger", .bonus = 0}}},
        {.minute = 2880,
         .level = 0,
         .left = {},
         .ended = {"morale_killed_innocent", "morale_gravedigger"}}};
    auto now = 0;
    for (const auto& s : samples) {
        CAPTURE(s.minute);
        pass_minutes(s.minute - now);
        now = s.minute;
        check_readings(s.left);
        for (const auto& type : s.ended) {
            CAPTURE(type);
            CHECK_FALSE(who.has_morale(morale_type(type)));
        }
        CHECK(who.get_morale_level() == s.level);
        saves.capture("fade_" + std::to_string(s.minute));
    }
}

/// Add each type, wait 90 minutes and add it again. Each row shows one rule of the second call.
auto stacking(const native_saves& saves) -> void {
    auto& who = get_avatar();
    who.clear_morale();
    struct sample {
        feeling first;
        feeling second;
        int after;
    };
    const auto samples = std::vector<sample>{
        // The same sign gives the root of the sum of squares: 20 and 10 make 22.
        {.first = {.type = "morale_food_hot", .bonus = 20, .most = 40},
         .second = {.type = "morale_food_hot", .bonus = 10, .most = 40},
         .after = 22},
        // The faded bonus counts, not the first one: 10 and 10 make 14.
        {.first =
             {.type = "morale_honey", .bonus = 20, .most = 100, .lasts = 2_hours, .fades = 1_hours},
         .second =
             {.type = "morale_honey", .bonus = 10, .most = 100, .lasts = 2_hours, .fades = 1_hours},
         .after = 14},
        // The maximum of the second call limits the result, also below the bonus before it.
        {.first = {.type = "morale_game", .bonus = 18, .most = 20},
         .second = {.type = "morale_game", .bonus = 18, .most = 20},
         .after = 20},
        {.first = {.type = "morale_shower", .bonus = 30, .most = 30},
         .second = {.type = "morale_shower", .bonus = 5, .most = 10},
         .after = 10},
        // A capped call adds the full bonus: 4 and 4 make 8.
        {.first = {.type = "morale_music", .bonus = 4, .most = 15, .lasts = 4_hours, .capped = true},
         .second =
             {.type = "morale_music", .bonus = 4, .most = 15, .lasts = 4_hours, .capped = true},
         .after = 8},
        // The opposite sign also adds the full bonus, and keeps the 270 minutes that are left.
        {.first = {.type = "morale_feeling_good", .bonus = 30, .most = 30},
         .second = {.type = "morale_feeling_good", .bonus = -50, .most = -50},
         .after = -20},
        // A shorter duration does not replace the longer time that is left.
        {.first = {.type = "morale_support", .bonus = 20, .most = 40, .fades = 5_hours},
         .second =
             {.type = "morale_support",
              .bonus = 10,
              .most = 40,
              .lasts = 1_hours,
              .fades = 30_minutes},
         .after = 22},
        // BN compares the sign of the bonus with the sign of the maximum. A maximum of 0 counts
        // as negative: a good bonus adds up in full and keeps the 150 minutes that are left,
        // but a bad one takes the root.
        {.first = {.type = "morale_accomplishment", .bonus = 10, .lasts = 4_hours},
         .second =
             {.type = "morale_accomplishment", .bonus = 10, .lasts = 8_hours, .fades = 6_hours},
         .after = 20},
        {.first = {.type = "morale_killed_friend", .bonus = -30},
         .second = {.type = "morale_killed_friend", .bonus = -40},
         .after = -50},
        // Signs that differ add up in full here too: the sum of -80 passes a maximum of 60, and
        // BN then uses the maximum with its own sign.
        {.first =
             {.type = "morale_food_bad",
              .item = "fungicide",
              .bonus = -40,
              .most = 60,
              .lasts = 4_hours},
         .second =
             {.type = "morale_food_bad",
              .item = "fungicide",
              .bonus = -40,
              .most = 60,
              .lasts = 4_hours},
         .after = 60}};
    for (const auto& s : samples) { feel(s.first); }
    const auto failure = morale_type("morale_failure");
    feel({.type = failure.str(), .bonus = -10, .most = -10});
    // A capped call with a maximum of 0 has no bonus, and BN adds no entry.
    feel({.type = "morale_scream", .bonus = -10, .capped = true});
    CHECK_FALSE(who.has_morale(morale_type("morale_scream")));
    CHECK(who.get_morale_level() == 7);
    saves.capture("stack_first");
    pass_minutes(90);
    CHECK(who.get_morale(morale_type("morale_honey")) == 10);
    CHECK(who.get_morale_level() == 5);
    saves.capture("stack_before");
    for (const auto& s : samples) {
        CAPTURE(s.first.type);
        feel(s.second);
        CHECK(who.get_morale(morale_type(s.first.type)) == s.after);
    }
    // Two opposite bonuses cancel, and the entry goes away.
    CHECK(who.has_morale(failure));
    feel({.type = failure.str(), .bonus = 10, .most = 10});
    CHECK_FALSE(who.has_morale(failure));
    CHECK(who.get_morale_level() == 21);
    saves.capture("stack_after");
    pass_minutes(100);
    check_readings(
        {{.type = "morale_food_hot", .bonus = 22},
         {.type = "morale_honey", .bonus = 2},
         {.type = "morale_feeling_good", .bonus = -19},
         {.type = "morale_support", .bonus = 22},
         {.type = "morale_accomplishment", .bonus = 19},
         {.type = "morale_food_bad", .bonus = 57}});
    CHECK(who.get_morale_level() == 18);
    saves.capture("stack_100");
    pass_minutes(49);
    check_readings(
        {{.type = "morale_feeling_good", .bonus = -16},
         {.type = "morale_accomplishment", .bonus = 0},
         {.type = "morale_food_bad", .bonus = 0}});
    CHECK_FALSE(who.has_morale(morale_type("morale_honey")));
    pass_minutes(1);
    CHECK_FALSE(who.has_morale(morale_type("morale_accomplishment")));
    CHECK_FALSE(who.has_morale(morale_type("morale_food_bad")));
    CHECK(who.get_morale_level() == -13);
    saves.capture("stack_150");
    pass_minutes(119);
    check_readings(
        {{.type = "morale_food_hot", .bonus = 11},
         {.type = "morale_game", .bonus = 10},
         {.type = "morale_feeling_good", .bonus = 0},
         {.type = "morale_support", .bonus = 0},
         {.type = "morale_killed_friend", .bonus = -25},
         {.type = "morale_shower", .bonus = 5}});
    pass_minutes(1);
    CHECK_FALSE(who.has_morale(morale_type("morale_feeling_good")));
    CHECK_FALSE(who.has_morale(morale_type("morale_support")));
    CHECK(who.get_morale_level() == -9);
    saves.capture("stack_270");
}

/// Optimists and grouches have a permanent entry of 9 or -9, which also scales every entry by
/// 1.2 or 0.8. BN cuts off the fraction of each entry first after decay and again after this
/// factor. Both traits together multiply their factors.
auto temper(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto optimist = trait_id("OPTIMISTIC");
    const auto grouch = trait_id("BADTEMPER");
    struct sample {
        std::string stage;
        std::vector<trait_id> traits;
        int level;
        int later;
    };
    const auto samples = std::vector<sample>{
        {.stage = "optimist", .traits = {optimist}, .level = -8, .later = -4},
        {.stage = "grouch", .traits = {grouch}, .level = -28, .later = -22},
        {.stage = "both", .traits = {optimist, grouch}, .level = -16, .later = -12}};
    for (const auto& s : samples) {
        CAPTURE(s.stage);
        who.clear_morale();
        for (const auto& t : s.traits) { who.set_mutation(t); }
        CHECK(who.has_morale(morale_type("morale_perm_optimist")) == who.has_trait(optimist));
        CHECK(who.has_morale(morale_type("morale_perm_badtemper")) == who.has_trait(grouch));
        feel({.type = "morale_chat", .bonus = 7, .most = 7});
        feel({.type = "morale_killed_monster", .bonus = -27, .most = -27});
        CHECK(who.get_morale_level() == s.level);
        saves.capture(s.stage + "_start");
        pass_minutes(240);
        check_readings(
            {{.type = "morale_chat", .bonus = 5}, {.type = "morale_killed_monster", .bonus = -21}});
        CHECK(who.get_morale_level() == s.later);
        saves.capture(s.stage + "_later");
        for (const auto& t : s.traits) { who.unset_mutation(t); }
        CHECK_FALSE(who.has_morale(morale_type("morale_perm_optimist")));
        CHECK_FALSE(who.has_morale(morale_type("morale_perm_badtemper")));
    }
}

/// An effect can own a permanent entry, which ends with the effect. Prozac has no entry: it
/// takes away three quarters of a bad total, and a bad reaction does the same to a good one.
auto drugs(const native_saves& saves) -> void {
    auto& who = get_avatar();
    who.clear_morale();
    const auto drunk = efftype_id("drunk");
    const auto prozac = efftype_id("took_prozac");
    const auto reaction = efftype_id("took_prozac_bad");
    who.add_effect(drunk, 250_minutes);
    REQUIRE(who.get_effect_int(drunk) == 3);
    check_readings({{.type = "morale_drunk", .bonus = 25}});
    CHECK(who.get_morale_level() == 25);
    saves.capture("drunk_start");
    pass_minutes(120);
    check_readings({{.type = "morale_drunk", .bonus = 25}});
    saves.capture("drunk_later");
    who.remove_effect(drunk);
    CHECK_FALSE(who.has_morale(morale_type("morale_drunk")));
    CHECK(who.get_morale_level() == 0);

    feel({.type = "morale_killed_innocent", .bonus = -100, .lasts = 2_days});
    feel({.type = "morale_chat", .bonus = 30, .most = 30});
    CHECK(who.get_morale_level() == -70);
    saves.capture("prozac_before");
    who.add_effect(prozac, 12_hours);
    CHECK(who.get_morale_level() == -17);
    saves.capture("prozac_bad_mood");
    who.rem_morale(morale_type("morale_killed_innocent"));
    CHECK(who.get_morale_level() == 30);
    saves.capture("prozac_good_mood");
    who.add_effect(reaction, 12_hours);
    CHECK(who.get_morale_level() == 7);
    saves.capture("prozac_reaction");
    // Without prozac the reaction does nothing.
    who.remove_effect(prozac);
    CHECK(who.get_morale_level() == 30);
    who.remove_effect(reaction);
}

/// Give the survivor one entry of every type in morale_types.json. After six hours only the
/// 14 types that can be permanent are left. The optimist and the grouch entry are two of them,
/// so each 10 counts as 9.
auto all_types(const native_saves& saves) -> void {
    auto& who = get_avatar();
    who.clear_morale();
    auto types = std::vector<morale_type>{};
    for (auto n = 0; int_id<morale_type_data>(n).is_valid(); ++n) {
        const auto& type = int_id<morale_type_data>(n).id();
        // The test program always loads the TEST_DATA mod, which adds this one.
        if (type != morale_type("morale_test")) { types.push_back(type); }
    }
    REQUIRE(types.size() == 89);
    REQUIRE(std::ranges::count_if(types, [](const auto& t) { return t->is_permanent(); }) == 14);
    for (const auto& t : types) {
        const auto forever = t->is_permanent();
        feel({.type = t.str(),
              .bonus = 10,
              .lasts = forever ? 0_turns : 6_hours,
              .fades = forever ? 0_turns : 3_hours});
    }
    const auto check = [&](const int fading_bonus, const int level) {
        for (const auto& t : types) {
            CAPTURE(t.str());
            CHECK(who.get_morale(t) == (t->is_permanent() ? 10 : fading_bonus));
        }
        CHECK(who.get_morale_level() == level);
    };
    check(10, 84);
    saves.capture("types_start");
    pass_minutes(240);
    check(8, 69);
    saves.capture("types_240");
    pass_minutes(120);
    check(0, 33);
    for (const auto& t : types) {
        CAPTURE(t.str());
        CHECK(who.has_morale(t) == t->is_permanent());
    }
    saves.capture("types_360");
}

/// Record the morale list of BN: how entries fade, stack and add up to one level, what traits
/// and drugs change, and one entry of each type. Each stage has a save, so CRT can import the
/// list, wait the same time and compare. No rule here rolls dice, but the seed is fixed for
/// the effects.
TEST_CASE_METHOD(native_saves, "rusty_twilight_morale_ledger", "[.][crt_native_morale_ledger]") {
    prepare("CRT Diarist", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    fading(*this);
    stacking(*this);
    temper(*this);
    drugs(*this);
    all_types(*this);
}

} // namespace
#endif
