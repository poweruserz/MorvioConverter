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
