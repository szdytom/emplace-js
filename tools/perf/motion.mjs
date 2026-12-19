function simulate(steps) {
    let x = 0, v = 1;
    for (let i = 0; i < steps; i++) {
        v -= x * 0.01;
        x += v * 0.01;
    }
    return (x * 1e6) | 0;
}
console.log(simulate(100000));
