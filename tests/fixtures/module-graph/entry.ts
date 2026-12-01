import { offset } from "./static.js";

declare function mark(value: number): void;

const addOffset = (value: number) => value + offset;
mark(addOffset(1));
mark((await import("./dynamic.js")).ready);
mark(3);
