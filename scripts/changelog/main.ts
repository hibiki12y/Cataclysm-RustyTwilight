#!/usr/bin/env -S deno run --allow-run=git --allow-env=GH_TOKEN,GITHUB_TOKEN --allow-net=api.github.com
/** @module Build a local CRT changelog from Git and GitHub pull request metadata. */

import { Command } from "@cliffy/command"
import { mapValues, maxBy, minBy } from "jsr:@std/collections"

import { titleCase } from "https://deno.land/x/case@2.1.1/mod.ts"

import { fmtLink } from "./fmt_commit.ts"
import { type CommitInfo, parseCommit } from "./parse_commit.ts"
import { type Commit, readCommits } from "./read_commits.ts"
import { fetchPrIndex, groupRebaseMerges } from "./merged_prs.ts"
import { paragraph } from "./paragraph.ts"

const asSections = (group: Record<string, string>): string =>
  Object.entries(group)
    .map(([type, message]) => `### ${titleCase(type)}\n\n${message}`)
    .join("\n\n")

const formatCommitList = (items: { commit: Commit; info: CommitInfo }[]): string =>
  items
    .flatMap((x) =>
      fmtLink({
        subject: x.commit.subject,
        author: x.commit.author,
        coauthors: x.commit.coauthors,
      })
    )
    .toSorted((a, b) => a.pr - b.pr)
    .map(({ entry }) => entry)
    .join("\n")

const commitsSection = (changelog: Commit[]) => {
  const parsed = changelog
    .map((commit) => ({ commit, info: parseCommit(commit.subject) }))
    .filter((x): x is { commit: Commit; info: CommitInfo } => x.info !== null)

  const breaking = parsed.filter((x) => x.info.breaking)
  const regular = parsed.filter((x) => !x.info.breaking)

  const byTypes = Object.groupBy(regular, (x) => x.info.type)
  const regularMessages = mapValues(byTypes, formatCommitList)

  const messages: Record<string, string> = {}

  if (breaking.length > 0) {
    messages["Breaking Changes"] = formatCommitList(breaking)
  }

  Object.assign(messages, regularMessages)

  return asSections(messages) || "- no changes"
}

const authorsSection = (changelog: Commit[]) => {
  const byAuthors = mapValues(
    Object.groupBy(changelog.flatMap((x) => [x.author, ...x.coauthors]), (x) => x),
    (xs) => xs!.length,
  )

  return Object.entries(byAuthors)
    .sort((a, b) => b[1] - a[1])
    .map(([k, v]) => `- **${k}** with ${v} contributions`)
    .join("\n")
}

const isoDate = (date: Date | string) => new Date(date).toISOString().split("T")[0]

const redditTemplate = (commits: Commit[]) => {
  if (!commits.length) return "- no changes"
  const begin = minBy(commits, (x) => x.date)!.date
  const end = maxBy(commits, (x) => x.date)!.date
  return /*md*/ `
# Cataclysm: Rusty Twilight

Changes from ${isoDate(begin)} to ${isoDate(end)}.

## Contributors

${authorsSection(commits)}

## Changes

${commitsSection(commits)}

[Project and player guide](https://github.com/hibiki12y/Cataclysm-RustyTwilight) · [Issues](https://github.com/hibiki12y/Cataclysm-RustyTwilight/issues)
`
}

const main = new Command()
  .option(
    "-s, --since <ref>",
    "Same as git log --since. Accepts dates, SHAs, or tags (e.g., 2024-09-22, HEAD~10, v0.1)",
    { default: "last monday 1 week ago" },
  )
  .option(
    "-u, --until <ref>",
    "Same as git log --until. Accepts dates, SHAs, or tags (e.g., 2024-10-01, HEAD, v0.2)",
    { default: "today" },
  )
  .option("-r, --range <rev>", "Same as git log revision range (e.g., v0.1..HEAD)")
  .option("-o, --output <file>", "Output file to save changelog to")
  .option("-q, --quiet", "Do not print the changelog to stdout")
  .option("-f, --format <format>", "Output format (reddit or default)", {
    default: "default",
    value: (val: string) => {
      if (val !== "reddit" && val !== "default") {
        throw new Error(`Invalid format "${val}". Must be "reddit" or "default"`)
      }
      return val
    },
  })
  .description(paragraph`
      Generate a changelog from git commits.

      usage (at project root): deno task changelog --since 2024-09-22 --until 2024-09-30
      usage with revision range: deno task changelog --range 2024-09-22..HEAD

      For reddit format, switch to Markdown Editor when pasting the output into Reddit.
    `)
  .action(async ({ since, until, range, output, quiet = false, format }) => {
    const log = quiet ? () => {} : console.log

    const raw = await readCommits(range ? { range } : { since, until })
    const index = await fetchPrIndex({ repo: "hibiki12y/Cataclysm-RustyTwilight", commits: raw })
    const commits = groupRebaseMerges({ commits: raw, ...index })
    log(`${commits.length} commits found`)

    const changelog = format === "reddit" ? redditTemplate(commits) : commitsSection(commits)

    log(changelog)
    if (output) await Deno.writeTextFile(output, changelog)
  })

if (import.meta.main) {
  await main.parse(Deno.args)
}
