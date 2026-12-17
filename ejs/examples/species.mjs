class Results extends Array {}
class Scores extends Array {
    static get [Symbol.species]() { return Results; }
}
const scores = new Scores(10, 20, 30);
const doubled = scores.map(x => 2 * x);
console.log(JSON.stringify(doubled));
console.log(doubled instanceof Results, doubled instanceof Array);
