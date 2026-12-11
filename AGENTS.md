# Agent instructions

## Rules
- When working on github issues, create a feature branch off of `dev`, not `main`.
- Workflow:
  - Upon completing work:
    - For each file:
      - Explain with one line why the file had to be changed.
      - In one line give a bug risk assessment: if there is a bug in this file what breaks and the impact it may have on the feature or product (rank: high, medium, low).
    - Then commit, push and open a PR for the owner to review.
- Pull requests: write the PR body in the form of `.github/pull_request_template.md`. Read the template before you open the PR, and fill in each section: Summary, Decisions and changes, Changes (File / Why / Risk table, with the file lines and risk ratings above), and Checklist (each acceptance criterion of the issue, with how it was checked). `gh pr create --body` or `--body-file` does not add the template: give the filled-in template as the body.
- Issues: write new issues (and issue drafts) in the form of `.github/ISSUE_TEMPLATE/task.md`. Read the template first; do not copy the form of older issues or drafts. Fill in each section: the header fields (TDD issue ID, milestone, PRD IDs, Depends on), Summary, Read first, Proposed changes (UI and a Files table), Acceptance criteria (checkboxes), Test plan, and Open questions (a table with OQ-n IDs and one column per recommendation). The title starts with the issue ID (`<ID>: <title>`, for example `M4-03: …`), and the issue gets its milestone.
- Do not use hardcoded values. Use a named constant, a setting or a theme value. Use a literal only when there is a specific reason, and write the reason in a comment.

