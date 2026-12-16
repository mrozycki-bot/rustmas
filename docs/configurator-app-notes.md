# Configurator app: decisions and deviations for review

Written while implementing [configurator-app-plan.md](configurator-app-plan.md) without the owner
at hand (started 2026-12-16). Every place where the plan was unclear or had to be changed is
listed here, with what was decided. Newest at the end of each section.

## WP-A: `webapi-client`

- reqwest uses `default-features = false, features = ["json", "rustls-tls"]`. New methods
  `reject_lights`, `restore_lights`, `reference_raw`, `result`, with tests.

## WP-B: `capture-driver`

- Package `rustmas-capture-driver`, directory `capture-driver/`, main workspace member.
- `Rig::ask` returns `Result<Answer, String>` instead of `Answer`: standard input can be closed,
  and that has to stop the capture as before. `Rig::aim` takes the view, the kind and a reason
  (`Position` or `CameraReopened`), so that the terminal can word it as before.
- `Capture::run` returns the session ID and neither fetches nor saves the result. `fetch_csv` and
  `apply` are methods of `Capture` (they use the same outage handling); the configurator's
  `finish` calls them. `apply` returns the `ReplacePointsResponse`.
- `Options` lost `output`, `apply` and `server`; the configurator has its own `Options` around
  the driver's. Messages which quoted the server (`FewLightsFound`) get it from the frontend.
- The driver's own error texts (`Stop::Failed`) no longer mention CLI flags: "session 1 is a 3D
  session" instead of "has to be captured with the `capture` command", "the number of a resumed
  session cannot be changed" instead of "leave out -n", "Check that the server address is..."
  instead of "--server". The configurator adds the hints it had for the result and for applying
  ("Views can be captured again with --session ID --redo VIEW", "Try again with `apply --session
  ID`"). Everything printed through events and questions is word for word as before
  (`configurator/src/wording.rs`).
- Not done: the before/after comparison of a fake-camera run's text output (the configurator
  tests with the shared fake backend cover the finish, the wording was moved as is).
- The tests of the capture (52) moved to the driver; the fake backend and camera are public in
  `capture_driver::testing` (feature `testing`) so that the configurator's tests (finish, apply,
  centre, delete: `configurator/src/session/tests.rs`) can use them. The check that earlier typed
  input never answers a question belonged to the driver; it is now the terminal's `Studio` (it
  discards input before every question and aim) and is no longer tested.
