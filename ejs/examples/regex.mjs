const log = "id=12 price=19.95 qty=2 price=4.05";
const prices = log.match(/(?<=price=)\d+\.\d{2}/g);
console.log(prices.map(Number).reduce((sum, p) => sum + p, 0));
