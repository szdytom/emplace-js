import { offset } from "./static.js";
const addOffset = (value) => value + offset;
mark(addOffset(1));
mark((await import("./dynamic.js")).ready);
mark(3);
