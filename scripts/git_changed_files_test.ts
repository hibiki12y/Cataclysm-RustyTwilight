import { assertEquals } from "@std/assert"
import { parseGitNameStatus } from "./git_changed_files.ts"

Deno.test("parseGitNameStatus() maps native git status output to PR file shape", () => {
  assertEquals(
    parseGitNameStatus([
      "A\tdocs/en/new.md",
      "M\tcrates/crt/src/main.rs",
      "D\tdocs/ko/old.md",
      "R100\tdocs/en/before.md\tdocs/en/after.md",
      "C075\tcrates/crt/src/original.rs\tcrates/crt/src/copied.rs",
      "T\tdata/file.json",
    ].join("\n")),
    [
      { filename: "docs/en/new.md", status: "added" },
      { filename: "crates/crt/src/main.rs", status: "modified" },
      { filename: "docs/ko/old.md", status: "removed" },
      { filename: "docs/en/after.md", previous_filename: "docs/en/before.md", status: "renamed" },
      {
        filename: "crates/crt/src/copied.rs",
        previous_filename: "crates/crt/src/original.rs",
        status: "copied",
      },
      { filename: "data/file.json", status: "changed" },
    ],
  )
})
