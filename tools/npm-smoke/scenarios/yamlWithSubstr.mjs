// Only the nonnegative integer arguments used by this lexer are supported.
if (String.prototype.substr === undefined) {
    String.prototype.substr = function (start, length) {
        if (!Number.isInteger(start) || start < 0 ||
            (length !== undefined && (!Number.isInteger(length) || length < 0))) {
            throw new Error('Unexpected substr arguments');
        }
        return this.slice(start, length === undefined ? undefined : start + length);
    };
}
await import('./yamlParse.mjs');
