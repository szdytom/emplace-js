import "./static.js";

declare function mark(value: number): void;

mark(1);
await import("./dynamic.js");
mark(3);
