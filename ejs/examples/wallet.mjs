class Wallet {
    #balance = 0n;
    deposit(n) { this.#balance += n; }
    transfer(to, n) {
        if (n > this.#balance) throw new RangeError("overdraft");
        this.#balance -= n;
        to.deposit(n);
    }
    get balance() { return String(this.#balance); }
}

const a = new Wallet(), b = new Wallet();
a.deposit(2n ** 64n);
a.transfer(b, 7n);
try { b.transfer(a, 8n); }
catch (e) { console.log(e.message); }
console.log(a.balance, b.balance);
