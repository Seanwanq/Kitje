# Kitje

## Issue first: ticket → discussion → implementation

Every bug and every feature idea, including ones spotted in passing while working on something else, starts as an issue in Seanwanq/Kitje:

1. **Ticket.** Open the issue with the problem (repro steps for a bug, motivation for a feature), a proposed approach, and open questions. Add it to the GitHub Project "Kitje" with Status Todo; `gh issue create` does not do this on its own:
   `gh project item-add 4 --owner Seanwanq --url <issue url>`, then set Status.
2. **Discussion.** Settle the approach with the maintainer. The step is done when they agree to a concrete approach.
3. **Implementation.** Only then write code. Reference the issue in commits and the PR (`Fixes #N`) and move its Status to In Progress, then Done.
