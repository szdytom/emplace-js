async function reduce(n) {
    let sum = 0;
    for (let i = 0; i < n; ++i) sum += await Promise.resolve(i);
    return sum;
}
console.log(await reduce(4000));
