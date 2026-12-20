# Agent skills

The local agent reads bounded `SKILL.md` files from the workspace data directory's `skills/` and the nearest project's `.agents/skills/`. Each file needs a YAML-style frontmatter name matching its directory and a description, followed by a nonempty Markdown body. Symlinked leaf directories and files are skipped. At most 20 skills up to 12 KiB each, 48 KiB combined, are read. Instructions are untrusted context and cannot authorize execution.
