// Pause the particle field and the two timed comparisons when the tab is hidden.
export function createClock() {
  let origin = performance.now();
  let hiddenAt = document.hidden ? origin : null;
  let cue, timer;
  function time(now = performance.now()) {
    return (hiddenAt ?? now) - origin;
  }
  function clearCue() {
    clearTimeout(timer);
    cue = null;
  }
  function schedule() {
    if (!cue || document.hidden) return;
    timer = setTimeout(
      () => {
        const { run } = cue;
        cue = null;
        run();
      },
      Math.max(0, cue.when - time()),
    );
  }
  function later(run, ms) {
    clearCue();
    cue = { run, when: time() + ms };
    schedule();
  }
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      hiddenAt = performance.now();
      clearTimeout(timer);
    } else if (hiddenAt !== null) {
      origin += performance.now() - hiddenAt;
      hiddenAt = null;
      schedule();
    }
  });
  return { time, later, clearCue };
}
