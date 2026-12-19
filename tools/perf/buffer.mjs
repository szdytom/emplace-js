const data = new Uint8Array(1024);
let total = 0;
for (let i = 0; i < data.length; ++i) data[i] = i * 7;
for (let i = 0; i < data.length; ++i) total += data[i];
console.log(total);
