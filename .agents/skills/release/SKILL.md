---
name: Release
description: Release a project through its existing pipeline, or propose the harness pipeline when none exists. Use when the user asks to release, publish, ship, cut a version or create a release.
---

# Release

Ship a release through the pipeline the project already has. Inspect first, never
invent a release process, and only propose the harness pipeline when the project
has none.

## 1. Read the project policy

Read `AGENTS.md`, `README.md` and any release documentation. When present, read
`.harness.json` for the release configuration. Confirm:

- the current branch and whether the working tree is clean;
- whether CI is green on the commit to release;
- the latest tags and releases;
- who is allowed to release and which approvals or secrets are required.

If the working tree is dirty, stop and ask whether to commit first. If CI is red,
report it and ask before releasing.

## 2. Detect the existing release pipeline

Look for the project's own automation before suggesting anything:

| Evidence | What to inspect |
| --- | --- |
| `.github/workflows/*.yml` | Release, tag and publish workflows; `workflow_dispatch` inputs |
| `.gitlab-ci.yml`, `Jenkinsfile`, `.circleci/config.yml`, `azure-pipelines.yml` | Release stages and manual jobs |
| `.releaserc*`, `release.config.*`, `.changeset/` | semantic-release, changesets or similar |
| `goreleaser.yml`, `Makefile`, `package.json`, `scripts/` | Release commands and build steps |
| `git tag --sort=-v:refname` | Tag format and the current version |
| `gh release list`, `gh run list` | Previous releases and how they were triggered |

For GitHub, list the workflows when available:

```bash
gh workflow list
```

Then summarize, in a table:

- which system owns the release;
- the exact entry point (workflow file, manual job, CLI or tag push);
- the trigger and required inputs;
- how the version is chosen;
- the checks that gate the release;
- what gets published: tag, release notes, packages, artifacts, deploy.

If the pipeline is ambiguous or undocumented, ask before acting. Do not guess
input names or secrets.

## 3. If a pipeline exists, help trigger it

Follow the project's documented interface exactly. Do not replace it.

- **Manual workflow**: dispatch it with its real inputs. For GitHub:
  ```bash
  gh workflow run <workflow-file> -f <input>=<value>
  ```
- **Tag-driven release**: create the tag only when the project documents a tag
  push as the trigger, and use the tag format from the existing history.
- **CLI or script**: run the documented command from the documented directory.
- **External CI**: give the exact command or UI action and wait for the result.

Ask only for the inputs the pipeline actually needs, in one round. Typical inputs
are a version or bump type, a pre-release identifier, a summary and a confirmation
of the target commit.

Watch the run and read failures:

```bash
gh run list --workflow <workflow-file> --limit 1
gh run watch <run-id> --exit-status
gh run view <run-id> --log-failed
```

If the pipeline is broken, report the cause and ask before changing it. Do not
switch the project to a different release system on your own.

## 4. If no pipeline exists, propose the harness pipeline

Say plainly that the repository has no release pipeline, then offer the one the
harness generates:

- `.github/workflows/release.yml`, triggered by `workflow_dispatch` with `bump`,
  `preid`, `version` and `summary` inputs;
- `scripts/next-version.mjs` for tags-only versioning, or
  `scripts/bump-version.mjs` when the version lives in a file;
- `scripts/release-notes.mjs` with `docs/RELEASE_TEMPLATE.md` to generate notes
  from Conventional Commits;
- an optional CI gate and attached build artifacts;
- `vX.Y.Z` tags, with a hyphen for pre-releases.

Offer the harness setup flow (`project-setup` in the harness repository, or
`setup/SETUP.md`) for a full configuration, or show the generated files and apply
only the release slice after approval. Explain what will be created and which checks will gate the release.
Never write the pipeline silently.

Once configured, use the trigger in step 5.

## 5. Trigger the harness release pipeline

When the project uses the generated GitHub Actions workflow:

1. Collect the release inputs in one round: bump type (`patch` by default),
   pre-release identifier (`alpha` by default), an optional explicit version and
   a short summary.
2. Dispatch:
   ```bash
   gh workflow run release.yml \
     -f bump=<bump> \
     -f preid=<preid> \
     -f version="<explicit-version-or-empty>" \
     -f summary="<summary>"
   ```
3. Watch it:
   ```bash
   gh run list --workflow release.yml --limit 1
   gh run watch <run-id> --exit-status
   ```

An explicit version overrides the bump type. A version containing a hyphen is a
pre-release.

## 6. Verify the release

For GitHub releases:

```bash
git fetch --tags
gh release view <tag>
gh release view <tag> --json tagName,isPrerelease,assets
```

Confirm:

- the tag matches the project's format and was created from the intended commit;
- the release notes are not empty and follow the project template;
- the pre-release flag matches the version;
- the expected artifacts or packages are published;
- a version file matches the tag when the project stores the version there;
- any deploy triggered by the release succeeded.

## 7. Report

Report the version or tag, the release URL or package link, the source commit, the
pre-release flag, the artifact list and the run result. Say explicitly when any
step was skipped or is waiting for a human.

## On failure

- Read the failing job log or pipeline output.
- Report the cause and stop; do not hide a partial release.
- Never move, delete or reuse a published tag. Fix the problem and cut a new
  patch release.
- Never force-push and never rewrite published history to repair a release.

## Boundaries

- Never create tags, releases or packages by hand unless the project's documented
  trigger is a manual tag push.
- Never replace an existing release pipeline without explicit approval.
- Never invent a version, changelog entry or artifact that did not ship.
- Never move, delete or reuse a published tag.
- Never commit, push, tag or release unless the user asks.
