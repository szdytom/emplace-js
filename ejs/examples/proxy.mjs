const rows = new Proxy([10, 20], {});
console.log(rows[0], rows.length);
console.log(Array.isArray(rows));
console.log(JSON.stringify([0].concat(rows)));
const { proxy, revoke } = Proxy.revocable([], {});
revoke();
try { console.log(Array.isArray(proxy)); }
catch (e) { console.log(e.name); }
