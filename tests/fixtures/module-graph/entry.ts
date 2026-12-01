import { offset } from "./static.js";

declare function mark(value: number): void;

mark(1 + offset);
mark((await import("./dynamic.js")).ready);
mark(3);
