const p = { x: 1, y: 2, vx: 3, vy: -1 };
for (let i = 0; i < 16000; i++) {
    p.x += p.vx;
    p.y += p.vy;
}
console.log(p.x + p.y);
