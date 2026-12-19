const samples = [];
for (let i = 0; i < 500; i++) samples.push(i * i);
let total = 0;
for (let pass = 0; pass < 8; pass++) {
    for (let i = 0; i < samples.length; i++) total += samples[i];
}
console.log(total);
