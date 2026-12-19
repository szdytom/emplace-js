const line = "Name,Age,City\nAlice,32,東京\nBob,27,北京\n".repeat(300);
let fields = 0;
for (let i = 0; i < line.length; i++) {
    if (line.charCodeAt(i) === 44) fields++;
}
console.log(fields);
