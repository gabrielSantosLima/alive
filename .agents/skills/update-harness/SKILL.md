---
name: Update harness
description: Update a repository configured by the harness by refreshing the pinned skills, re-rendering generated files, verifying the setup and reporting drift. Use when the user asks to update, sync or upgrade the harness in a project.
---

# Update harness

Bring a harness-configured project up to date without touching application code.

## 1. Read the setup

Read `AGENTS.md` and `.harness.json`. Note:

- `skillsSource.mode`: `submodule`, `copy` or `none`;
- `skillsSource.path` and `skillsSource.url`;
- `harness.commit`, the pinned commit;
- the declared checks and the current branch;
- whether the working tree is clean.

If the tree is dirty, stop and ask whether to commit or stash first. Updating
never commits, pushes or tags.

## 2. Locate the harness

Use a local harness checkout when the user has one. Otherwise clone the URL from
`.harness.json` into a temporary directory:

```bash
git clone --depth 1 <harness-url> "$HARNESS_DIR"
```

Confirm that `$HARNESS_DIR/scripts/render.mjs` and
`$HARNESS_DIR/scripts/verify-setup.mjs` exist. Never edit the project's `.agents`
directory by hand.

## 3. Refresh the skill source

**Submodule mode**

```bash
git -C <project> submodule update --remote <skills-path>
git -C <project>/<skills-path> sparse-checkout set skills
git -C <project>/<skills-path> rev-parse HEAD
```

The last command is the new harness commit to record.

**Copy or none mode**

There is no submodule to update. Use the harness checkout as the source and its
`HEAD` as the new commit.

If the project intentionally pins an older harness commit, do not move it without
asking. Report the current pin and the available commit first.

## 4. Preview, then render

Run the renderer from the harness checkout, against the project, with a dry run
first:

```bash
node "$HARNESS_DIR/scripts/render.mjs" \
  --answers <project>/.harness.json \
  --target <project> \
  --merge \
  --skills-mode <mode> \
  --commit <new-commit> \
  --dry-run
```

Review the action list, then run the same command without `--dry-run`.

- `--merge` preserves existing `AGENTS.md` sections.
- Existing workflows are skipped, not overwritten.
- Never switch delivery mode without explicit approval.

## 5. Verify

```bash
node "$HARNESS_DIR/scripts/verify-setup.mjs" <project>
```

Every check must pass, except the documented note for an uninitialized submodule.
Fix the input and re-render; never edit generated files by hand.

## 6. Review and report

```bash
git -C <project> status --short
git -C <project> diff --stat
git -C <project> diff -- .agents AGENTS.md .harness.json
```

Report:

- the old and new harness commits;
- which skills were refreshed;
- files merged, created, skipped or unchanged;
- the verification result;
- drift or manual steps the user must resolve.

Do not commit, push, tag or open a release. The user decides when to ship the
update.

## Boundaries

- Never edit `.agents/` or generated files by hand.
- Never overwrite an existing workflow without explicit approval.
- Never change application code.
- Never switch the skills delivery mode on your own.
- Never commit, push or tag unless the user asks.
- Never claim the update succeeded when verification failed.
