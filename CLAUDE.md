# Rules for agents

## Rules
- When working on github issues, create a feature branch off of `dev`, not `main`.
- Workflow:
  - Before starting work:
    - List the files you expect to work on.
  - Upon completing work:
    - For each file:
      - Explain with one line why the file had to be changed.
      - In one line give a bug risk assessment: if there is a bug in this file what breaks and the impact it may have on the feature or product (rank: high, medium, low).
    - Then commit, push and open a PR for the owner to review.
- Do not use hardcoded values. Use a named constant, a setting or a theme value. Use a literal only when there is a specific reason, and write the reason in a comment.
