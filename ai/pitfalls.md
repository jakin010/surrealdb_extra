# Pitfalls

## Every task

What earlier work learned the hard way, whatever the area. Most of it
comes back in review after the tests have passed.

- **List the cases before writing the code**, and write a test for each:
  every shape a type or value can take, in every position (first, middle,
  nested), empty and non-empty, and every failure path. Include the odd
  names the escaping rules list (keywords, `NaN`), and for a stream every
  event kind and every way to stop it. Fixing only what a review reports
  takes round after round.
- **Test flows that change the same record interleaved**, not only one at a
  time: start each inside the other's open window, and run their
  transactions at the same moment. Each flow can be right alone and wrong
  together.
- **Run an adversarial review before calling it done**, with a skeptic
  checking each finding.
- **Decide edge semantics once** (an empty result, what a failure blocks),
  write them in the docs and apply them everywhere at the same time. In a
  feature, settle each call's edge answers (unknown, deleted, denied,
  changed since start, concurrent) in the spec before its tickets, or
  each agent decides them in code.
- **A config rule that an override can satisfy** (an env var, a flag) is
  checked after the overrides apply, not on the file alone; test the file
  and the override together.
- **Probe the real system first** (a database's types, a tool's output) and
  keep the results as test cases. A spec's examples are run too, after
  applying the spec's own rules to them (escaping, precedence).
- **Several processes sharing files or locks:** before coding, write down
  for each step what every other process and reader sees. Write your own
  mark before checking for the other side's, and change shared files only
  while holding the lock.
- **Moving code into a library changes messages** unless you watch for it.
  Compare the output before and after; keep app-specific wording in the app
  through callbacks, hooks or result enums.
- **Before adding a file, find the CLAUDE.md pattern that places it;**
  if none does, ask the user first.
- **When a check starts reading a field, update everything that writes the
  rows:** seed data, test helpers, hand-made fixtures.
- **Before writing a helper, grep for copies** and place it as CLAUDE.md's
  "Where code goes" says. Before merging two that look alike, read both:
  many "duplicates" behave differently. This holds for private modules and
  traits too: a trait parallel to an existing one reuses its sealed trait.
  Reviews look for these copies, not only for copied logic.
- **What the plan promises (a review, a comparison) is done or called off
  in the report**, never dropped silently.
- **A public type callers build with a full literal can't gain a field**
  without breaking them. Add new functions or types instead. Check a
  request's proposed signatures against the existing API before planning.
- **Docs:** check every code sample against the real signatures and error
  types, and probe every claim about what an external system does. A
  reusable library's docs name no particular program.
- **Another agent in the same checkout:** ask which files it touches and
  stay out of them, and skip any build-cache clean-up. Share one build
  folder; a build folder per agent can fill the disk.
- **Rounds of agents:** before each round, check the usage limits, free
  disk, and that external services are up. An agent the limit stopped is
  resumed with its context, not started again. Tickets that edit the same
  file run one at a time; a ticket's `touches` names the shared files its
  flow reaches (extensions, middleware, test helpers, schema). A ticket's
  note that it changed a file outside its touches is checked, not trusted.
  Before a parallel round, add the module declarations, the re-exports and
  every type, private helper and test helper two tickets of the round
  share, so each ticket compiles and tests alone and none writes its own
  copy; a ticket that needs private code it can't reach flags it. A layout
  change decided mid-build is one move ticket between rounds, with the
  later tickets' `touches` rewritten first. Agents of a round share one
  checkout, so the check fails on each other's half-done files: an agent
  commits when only other tickets' files fail, and the session runs the
  full check after the round.

## Cargo

- In a git worktree, set `CARGO_TARGET_DIR` to the main checkout's
  `target/`; a plain `cargo` run builds a second target folder there.
- A method added to a trait the public types implement (sealed or not)
  shows in rustc's "a method with a similar name" hints in users' errors;
  check the trybuild `.stderr` diffs for it.

## Shell

- A command whose text doesn't parse (an unmatched quote or backtick, also
  inside a heredoc) runs nothing, not even the lines before it. Check that an
  append happened before building on it.
- zsh: an unquoted `$var` does **not** split into words: `for f in $files`
  loops once. Use `${=var}` or `while read -r`.

<!-- Add one section per tool or library as its traps turn up. -->
