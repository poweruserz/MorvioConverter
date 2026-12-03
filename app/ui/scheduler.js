// Runs at most `n` tasks at once, the rest in the order they came: previews for hundreds of
// files would otherwise start hundreds of ffmpeg processes together.

export function limit(n) {
  let active = 0;
  const waiting = [];
  const next = () => {
    if (active >= n || !waiting.length) return;
    const { task, resolve, reject } = waiting.shift();
    active++;
    Promise.resolve()
      .then(task)
      .then(resolve, reject)
      .finally(() => {
        active--;
        next();
      });
  };
  return (task) =>
    new Promise((resolve, reject) => {
      waiting.push({ task, resolve, reject });
      next();
    });
}

/** Runs `run` once in the next frame, however often the function it gives back is called before. */
export function perFrame(run, schedule = requestAnimationFrame) {
  let pending = false;
  return () => {
    if (pending) return;
    pending = true;
    schedule(() => {
      pending = false;
      run();
    });
  };
}
