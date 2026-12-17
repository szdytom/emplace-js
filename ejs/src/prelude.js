globalThis.print = function (...args) {
    let line = "";
    for (let i = 0; i < args.length; ++i) {
        const value = args[i];
        let text;
        if (value !== null && typeof value === "object") {
            try { text = JSON.stringify(value); } catch {}
        }
        if (i) line += " ";
        line += text === undefined ? String(value) : text;
    }
    __ejsWrite(line);
};
globalThis.console = { log: print };
globalThis.__ejsDisplay = print;
