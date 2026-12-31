#!/usr/bin/env python3

import argparse
import json
from pathlib import Path
import re

# no one references these, but we may want them again some day
OBSOLETE_TOPICS = [
    "TALK_DENY_GUARD", "TALK_FRIEND_UNCOMFORTABLE", "TALK_USE_ITEM", "TALK_GIVE_ITEM"
]


def strip_jsonc(text):
    "Drop comments and trailing commas outside strings."
    text = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/',
                  lambda m: m.group(1) or " ", text, flags=re.S)
    return re.sub(r'("(?:\\.|[^"\\])*")|,(?=\s*[]}])',
                  lambda m: m.group(1) or "", text)


def get_dialogue_from_json(paths):
    """Read each game record once, including files directly below a root."""
    files = set()
    for path in paths:
        path = path.resolve()
        if path.is_dir():
            files.update(p for p in path.rglob("*") if p.suffix in (".json", ".jsonc")
                         and p.is_file() and not p.is_symlink())
        elif path.is_file() and path.suffix in (".json", ".jsonc"):
            files.add(path)
        else:
            raise SystemExit(f"Expected a JSON file or directory: {path}")
    if not files:
        raise SystemExit("No JSON files found")

    dialogue = []
    for path in sorted(files):
        text = path.read_text(encoding="utf-8")
        try:
            rows = json.loads(strip_jsonc(text))
        except json.JSONDecodeError as error:
            raise SystemExit(f"{path}: {error}") from error
        if isinstance(rows, dict):
            rows = [rows]
        if not isinstance(rows, list):
            raise SystemExit(f"{path}: expected an object or an array")
        dialogue.extend(r for r in rows if isinstance(r, dict)
                        and r.get("type") in ("npc", "talk_topic"))
    count = sum(r["type"] == "talk_topic" for r in dialogue)
    print(f"Checked {len(files)} files and {count} talk topic records.")
    return dialogue


def first_topics(value):
    """A speaker effect can change the next conversation's starting topic."""
    if isinstance(value, list):
        for entry in value:
            yield from first_topics(entry)
    elif isinstance(value, dict):
        for key, entry in value.items():
            if key == "npc_first_topic" and isinstance(entry, str):
                yield entry
            elif isinstance(entry, (dict, list)):
                yield from first_topics(entry)


def add_topic_by_chat(topics, topic_id, topic_branches=None, this_ids=None):
    topics.setdefault(topic_id, {})
    if topic_branches is not None:
        topic_branches.setdefault(topic_id, {"responses": [], "ends": False, "parent": None})
    if this_ids is not None:
        this_ids.append(topic_id)
    topics[topic_id]["in_response"] = True


def add_topic_by_id(topics, topic_id, topic_branches=None, this_ids=None):
    if topic_id in OBSOLETE_TOPICS:
        return
    if topic_branches is not None:
        topic_branches.setdefault(topic_id, {"responses": [], "ends": False, "parent": None})
    if this_ids is not None:
        this_ids.append(topic_id)
    topics.setdefault(topic_id, {})
    topics[topic_id]["valid"] = True


def add_topic_by_response(topics, response, topic_branches=None, this_ids=None):
    topic_id = response.get("topic")
    if not topic_id:
        return
    topics.setdefault(topic_id, {})
    topics[topic_id]["in_response"] = True
    if not topic_branches:
        return
    for parent_id in this_ids:
        if topic_id == "TALK_DONE":
            topic_branches[parent_id]["ends"] = True
        elif topic_id == "TALK_NONE":
            for previous_id in topic_branches:
                if parent_id in topic_branches[previous_id]["responses"]:
                    topic_branches[parent_id]["responses"].append(previous_id)
        else:
            topic_branches[parent_id]["responses"].append(topic_id)


def parse_response(topics, response, topic_branches=None, this_ids=None):
    if response.get("topic"):
        add_topic_by_response(topics, response, topic_branches, this_ids)
    else:
        success_r = response.get("success", {})
        add_topic_by_response(topics, success_r, topic_branches, this_ids)
        failure_r = response.get("failure", {})
        add_topic_by_response(topics, failure_r, topic_branches, this_ids)


def validate(dialogue):
    topics = {}
    topic_branches = {
        "TALK_TRAIN": {"responses": ["TALK_TRAIN_START"], "ends": False, "parent": None},
        "TALK_HOW_MUCH_FURTHER": {"responses": ["TALK_DONE"], "ends": True, "parent": None},
        "TALK_SEDATED": {"responses": ["TALK_DONE"], "ends": True, "parent": None},
    }
    # Topics provided by the original BN engine.
    defined_ids = [ "TALK_NONE", "TALK_DONE", "TALK_TRAIN", "TALK_HOW_MUCH_FURTHER",
                    "TALK_SEDATED" ]
    for topic_id in defined_ids:
        add_topic_by_id(topics, topic_id)

    # Entry points referenced by the original BN engine.
    referenced_ids = [ "TALK_WAKE_UP", "TALK_RADIO", "TALK_MISSION_DESCRIBE_URGENT",
                    "TALK_MISSION_DESCRIBE", "TALK_SHELTER", "TALK_SIZE_UP", "TALK_LOOK_AT",
                    "TALK_OPINION", "TALK_SHOUT", "TALK_STRANGER_AGGRESSIVE", "TALK_LEADER",
                    "TALK_TRAIN_START", "TALK_STOLE_ITEM", "TALK_SEDATED" ]
    for topic_id in referenced_ids:
        add_topic_by_chat(topics, topic_id)

    # TALK_TRAIN_START is technically not a start id
    start_topics = { "TALK_RADIO", "TALK_LEADER", "TALK_FRIEND", "TALK_STOLE_ITEM",
                     "TALK_MISSION_DESCRIBE_URGENT", "TALK_SEDATED", "TALK_WAKE_UP",
                     "TALK_MUG", "TALK_STRANGER_AGGRESSIVE", "TALK_STRANGER_SCARED",
                     "TALK_STRANGER_WARY", "TALK_STRANGER_FRIENDLY", "TALK_STRANGER_NEUTRAL",
                     "TALK_SHELTER", "TALK_CAMP_OVERSEER" }
    for talk_topic in dialogue:
        for entry in first_topics(talk_topic):
            start_topics.add(entry)
            add_topic_by_chat(topics, entry, topic_branches)
        if talk_topic.get("type") == "npc":
            chat = talk_topic.get("chat")
            if chat:
                start_topics.add(chat)
                add_topic_by_chat(topics, chat, topic_branches)
            continue
        if talk_topic.get("type") != "talk_topic":
            continue

        topic_id = talk_topic.get("id")
        this_ids = []
        if isinstance(topic_id, list):
            for loop_topic_id in topic_id:
                add_topic_by_id(topics, loop_topic_id, topic_branches, this_ids)
        else:
            add_topic_by_id(topics, topic_id, topic_branches, this_ids)
        for response in talk_topic.get("responses", []):
            parse_response(topics, response, topic_branches, this_ids)
        repeated = talk_topic.get("repeat_responses", [])
        if isinstance(repeated, list):
            for repeated in talk_topic.get("repeat_responses", []):
                response = repeated.get("response", {})
                parse_response(topics, response, topic_branches, this_ids)
        else:
            response = repeated.get("response", {})
            parse_response(topics, response, topic_branches, this_ids)

    missing = set()
    for topic_id, topic_record in topics.items():
        if not topic_record.get("valid", False):
            missing.add(topic_id)
            if topic_id in start_topics:
                print(f"talk topic {topic_id} referenced in an NPC chat but not defined")
            else:
                print(f"talk topic {topic_id} referenced in a response but not defined")
        if not topic_record.get("in_response", False):
            print(f"talk topic {topic_id} defined but not referenced in a response")
        if topic_id in OBSOLETE_TOPICS:
            print(f"talk topic {topic_id} referenced despite being listed as obsolete.")

    no_change = False
    passes = 0
    while not no_change and passes < len(topic_branches):
        no_change = True
        passes += 1
        for topic_id in topic_branches:
            branch_record = topic_branches[topic_id]
            if branch_record["ends"] or not topics[topic_id].get("valid", False):
                continue
            for response_id in branch_record["responses"]:
                if topic_branches.get(response_id, {}).get("ends", False):
                    branch_record["ends"] = True
                    no_change = False
                    break

    no_change = False
    passes = 0
    while not no_change and passes < len(topic_branches):
        no_change = True
        passes += 1
        for topic_id in topic_branches:
            # skip undefined topics
            if not topics[topic_id].get("valid", False):
                continue
            branch_record = topic_branches[topic_id]
            if branch_record["parent"] not in start_topics and topic_id in start_topics:
                branch_record["parent"] = topic_id
                no_change = False
            if not branch_record["parent"]:
                continue
            for response_id in branch_record["responses"]:
                response_record = topic_branches.get(response_id)
                if response_record is None or response_record["parent"] in start_topics:
                    continue
                response_record["parent"] = branch_record["parent"]
                no_change = False

    skip_topics = ["TALK_DONE", "TALK_SIZE_UP", "TALK_LOOK_AT", "TALK_OPINION", "TALK_SHOUT"]

    for topic_id in topic_branches:
        if topic_id in skip_topics or not topics[topic_id].get("valid"):
            continue
        branch_record = topic_branches[topic_id]
        if not branch_record["ends"]:
            print(f"{topic_id} does not reach TALK_DONE")
        if branch_record["parent"] not in start_topics:
            print(f"no path from a start topic to {topic_id}")

    return missing


def main():
    parser = argparse.ArgumentParser(description="Check talk references and reachability.")
    parser.add_argument("paths", nargs="+", type=Path, help="JSON/JSONC files or directories")
    parser.add_argument("--check-missing", type=Path, metavar="FILE",
                        help="Fail if undefined topics differ from the recorded BN list")
    args = parser.parse_args()
    missing = validate(get_dialogue_from_json(args.paths))
    if args.check_missing is not None:
        known = args.check_missing.read_text(encoding="utf-8").splitlines()
        if known != sorted(set(known)) or "" in known:
            parser.error("Expected sorted, nonempty, unique topic names")
        if sorted(missing) != known:
            new = sorted(missing.difference(known))
            gone = sorted(set(known).difference(missing))
            raise SystemExit(f"New undefined topics: {new}. No longer missing: {gone}.")
        print(f"Matched {len(known)} undefined topics from the BN reference.")


if __name__ == "__main__":
    main()
