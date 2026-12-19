let seed = 1234567, sum = 0, remaining = 60000;
while (remaining > 0) {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    sum += seed & 255;
    remaining--;
}
console.log(sum);
