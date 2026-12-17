const log = "id=12 price=19.95 qty=2 price=4.05";
const prices = Array.from(log.matchAll(/price=(\d+\.\d{2})/g), m => Number(m[1]));
console.log(prices.reduce((sum, p) => sum + p, 0));
