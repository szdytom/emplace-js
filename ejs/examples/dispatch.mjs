const handlers = [
    (value, scale = 2) => value * scale,
    (value, index) => value + index,
    (...args) => args.length
];
for (const fn of handlers) {
    const args = fn.length === 1 ? [10] : [10, 3];
    console.log(fn.length, fn(...args));
}
