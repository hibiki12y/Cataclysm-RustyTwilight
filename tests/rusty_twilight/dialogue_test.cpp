#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "dialogue.h"
#    include "game.h"
#    include "game/mission.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "npctalk.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Show a topic as the dialogue window does: the line, its speaker effects and
/// the answers. Then take one answer and return the next topic.
auto talk(dialogue& d, const std::string& answer) -> std::string {
    const auto topic = d.topic_stack.back();
    const auto line = d.dynamic_line(topic);
    d.gen_responses(topic);
    d.apply_speaker_effects(topic);
    WARN("topic " << topic.id << " line '" << line << "'");
    auto next = std::string{};
    for (auto& response : d.responses) {
        const auto option = response.create_option_line(d, 'a');
        WARN("  answer '" << response.text << "' -> " << response.success.next_topic.id);
        if (next.empty() && response.text.find(answer) != std::string::npos) {
            const auto after = response.success.apply(d);
            next = after.id;
            d.add_topic(after);
        }
    }
    REQUIRE_FALSE(next.empty());
    return next;
}

auto show(const std::string& when, const npc& who) -> void {
    WARN(
        when << " " << who.name << " first_topic " << who.chatbin.first_topic << " offered "
             << who.chatbin.missions.size() << " assigned " << who.chatbin.missions_assigned.size()
             << " attitude " << static_cast<int>(who.get_attitude()) << " trust "
             << who.op_of_u.trust);
    for (auto* m : who.chatbin.missions) {
        WARN(when << " offers " << m->get_type().id.str() << " uid " << m->get_id());
    }
}

/// Finish the first greeting of two residents, which changes the first topic of
/// one and a variable of each. A third resident offers a mission that nobody
/// took. Save before and after the talks.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dialogue", "[.][crt_native_dialogue]") {
    prepare("CRT Guest");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    const auto spawn = [&](const std::string& id, const point& offset) -> npc& {
        const auto made = here.place_npc(who.bub_pos() + offset, string_id<npc_template>(id), true);
        g->load_npcs();
        auto* const found = g->find_npc(made);
        REQUIRE(found != nullptr);
        return *found;
    };
    auto& joth = spawn("marloss_evan_1", point(-2, 0));
    auto& cyborg = spawn("cyborg_rescued", point(0, -2));
    auto& dave = spawn("refugee_beggar2", point(0, 2));
    show("before", joth);
    show("before", cyborg);
    show("before", dave);
    CHECK(joth.chatbin.first_topic == "TALK_MARLOSS_EVAN_JOTH_1");
    CHECK(dave.chatbin.missions.size() == 1);
    capture("strangers");

    {
        auto d = dialogue();
        d.alpha = &who;
        d.beta = &joth;
        joth.chatbin.check_missions();
        d.add_topic(joth.chatbin.first_topic);
        talk(d, "Tap him");
        talk(d, "I suppose I am");
        const auto topic = d.topic_stack.back();
        WARN("topic " << topic.id << " line '" << d.dynamic_line(topic) << "'");
    }
    {
        auto d = dialogue();
        d.alpha = &who;
        d.beta = &cyborg;
        d.add_topic(cyborg.chatbin.first_topic);
        talk(d, "Sorry, I'm nobody");
    }
    show("after", joth);
    show("after", cyborg);
    show("after", dave);
    const auto first_meet = who.get_value("npctalk_var_dialogue_first_meet_Joth_Luteus");
    const auto plain_meet = who.get_value("npctalk_var___dialogue_first_meet_Joth_Luteus");
    const auto talked = cyborg.get_value("npctalk_var_dialogue_cyborg_cyborg_has_talked");
    WARN(
        "player var '" << first_meet << "' or '" << plain_meet << "' cyborg var '" << talked << "'");
    CHECK(joth.chatbin.first_topic == "TALK_MARLOSS_EVAN_JOTH_1a");
    CHECK(talked == "yes");
    WARN("mission types " << mission_type::get_all().size());
    CHECK(mission_type::get_all().size() == 177);
    capture("met");
}

} // namespace
#endif
