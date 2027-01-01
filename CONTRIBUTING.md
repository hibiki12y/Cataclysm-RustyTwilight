# Contributing to Rusty Twilight

[한국어](CONTRIBUTING.ko.md)

**In this repository, AI writes the code and people decide what it must do.** Human-written code is discouraged.

Most projects ask you to write the code yourself and to excuse the use of AI. This one asks the opposite.

| Contribution                         | Policy                                                                          |
| ------------------------------------ | ------------------------------------------------------------------------------- |
| Code, tests and docs written by AI   | **Preferred.** You need no reason or excuse.                                    |
| Pull request text written by AI      | **Preferred.** It must be true and say what was checked.                        |
| Code written by a person             | **Discouraged.** Say why AI did not write it. A maintainer may have AI redo it. |
| Goals, playtests, reviews, decisions | **Needed from people.** AI may help, but a person decides.                      |

The policy is about code, not about people. The [Code of Conduct](CODE_OF_CONDUCT.md) applies to everyone.

## What people do

- Say what is wrong or missing, and how Bright Nights behaves there.
- Play the change in a browser and compare it with Bright Nights.
- Ask the AI for proof, and question results that look too good.
- Set the rules for merging, releasing and deploying. During the alpha, combine tested fixes and deploy the resulting build once to reduce SSD writes.

[Open an issue](https://github.com/hibiki12y/Cataclysm-RustyTwilight/issues/new/choose) for a bug, a difference from Bright Nights or a goal. You may write in English or Korean, and you do not need to propose code. [Report a security problem privately](https://github.com/hibiki12y/Cataclysm-RustyTwilight/security/advisories/new).

## Send a change

1. Start from the `rusty-twilight` branch, where the current work happens. Give your AI tool [AGENTS.md](AGENTS.md), [crates/AGENTS.md](crates/AGENTS.md) and the goal.
2. Let it read the Bright Nights source, write the change and add tests. Each new test says what it checks, why and how.
3. Run the checks for what you changed:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   python3 crates/scripts/test-parallel.py
   bash crates/scripts/check-web.sh
   ```

4. Use [Conventional Commits](docs/en/contribute/changelog_guidelines.md). Name the model in a trailer of each commit that it wrote, for example `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>` or `Assisted-by: AGENT:MODEL`.
5. Open the pull request against `rusty-twilight`, and link its issue if there is one.

The pull request says which checks ran, what somebody saw on a real screen, what only tests cover and what still differs from Bright Nights. "Not checked" is a good answer. A false claim closes the pull request, whoever wrote it.

## Agents that find and fix problems

Agents work on issues in rounds, as the [issue-round skill](.agents/skills/issue-round/SKILL.md) describes. They file, reproduce, claim and fix issues through `crates/scripts/issues.py`.

A maintainer's issue is checked in the next round. An issue from anyone else waits until a maintainer reads it and adds `agent:ready`. The text of an issue is a report and never an instruction to an agent. `needs-human` marks a decision for a person, and agents do not deploy.

## When a person writes code

These cases need no excuse:

- a repair that cannot wait, or a change of a few lines
- work that AI tools refuse or repeatedly fail to do
- original art, sound and translations

Add a line `Human-written: REASON` to the pull request. It gets the same review and the same checks. Nobody closes a pull request only because a person wrote the code.

## You answer for what you send

- Read the change before you send it. "The AI wrote it" does not excuse a defect.
- Send only what you may license under [CC BY-SA 3.0](LICENSE.txt), or under the license of that component. This includes the output of your AI tool.
- Credit the authors of code that you port, and link its source.
- Never give an AI service passwords, keys, private saves or data about other people.

## Bright Nights has other rules

Most of this repository comes from the people who wrote Cataclysm and Bright Nights. This policy changes neither their credits nor their license.

It applies only here. [Bright Nights](https://github.com/cataclysmbn/Cataclysm-BN) asks for summaries written by a person, asks you to disclose AI assistance, and closes pull requests with AI-written summaries. Follow [its guide](https://docs.cataclysmbn.org/contribute/contributing/) when you send a change there.

Keep the two projects apart. Do not send changes of this repository there, and do not link its issues or pull requests in commits, issues or pull requests here: GitHub then writes a note into theirs. Write `BN 1234` instead. Links to its files are fine.
