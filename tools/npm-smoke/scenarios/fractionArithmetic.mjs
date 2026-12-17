import Fraction from '../node_modules/fraction.js/dist/fraction.mjs';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const tenth = new Fraction('0.1');
const fifth = new Fraction({ n: 2, d: 10 });
assert(tenth.add(fifth).equals(new Fraction(3, 10)), 'decimal addition lost exactness');
assert(new Fraction('3/7').mul('14/9').equals(new Fraction(2, 3)), 'fraction multiplication failed');
assert(new Fraction('1 1/2').div([3, 4]).equals(2), 'mixed number division failed');
assert(new Fraction('0.(3)').equals(new Fraction(1, 3)), 'repeating decimal parse failed');

const approx = new Fraction(0.33333).simplify(0.001);
assert(approx.toFraction() === '1/3', `simplify produced ${approx.toFraction()}`);
assert(new Fraction(5, 6).pow(2).toFraction() === '25/36', 'rational power failed');
assert(new Fraction(84, 105).gcd(new Fraction(30, 45)).toFraction() === '2/15', 'gcd failed');
assert(new Fraction(4, 9).lcm(new Fraction(10, 21)).toFraction() === '20/3', 'lcm failed');
assert(new Fraction(9, 4).toFraction(true) === '2 1/4', 'mixed fraction formatting failed');
assert(new Fraction('-7/3').abs().compare(2) === 1, 'compare failed');
assert(new Fraction(1, 3).valueOf() > 0.333 && new Fraction(1, 3).valueOf() < 0.334, 'numeric value failed');

const total = new Fraction('2.5').mul(4).sub('1/2');
assert(total.toString() === '9.5', `total rendered as ${total.toString()}`);
console.log(total.toFraction(), approx.toFraction(), new Fraction(4, 9).lcm(new Fraction(10, 21)).toString());
