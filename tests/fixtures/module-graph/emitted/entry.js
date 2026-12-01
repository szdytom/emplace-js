import { offset } from "./static.js";
mark(1 + offset);
mark((await import("./dynamic.js")).ready);
mark(3);
