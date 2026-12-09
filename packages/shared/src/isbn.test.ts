import { describe, expect, it } from "vitest";

import {
  containsIsbn,
  formatIsbn13,
  isValidIsbn10,
  isValidIsbn13,
  IsbnError,
  normalizeIsbn,
} from "./isbn";

describe("normalizeIsbn", () => {
  it("accepts hyphenated ISBN-13", () => {
    expect(normalizeIsbn("978-0-13-235088-4")).toBe("9780132350884");
    expect(normalizeIsbn(" 978 7 115 42802 8 ")).toBe("9787115428028");
  });

  it("converts ISBN-10", () => {
    expect(normalizeIsbn("0132350882")).toBe("9780132350884");
  });

  it("rejects wrong check digit", () => {
    expect(() => normalizeIsbn("9780132350885")).toThrow(IsbnError);
    expect(() => normalizeIsbn("0132350883")).toThrow(IsbnError);
  });

  it("rejects non-book EAN and bad length", () => {
    expect(() => normalizeIsbn("4006381333931")).toThrow(/978\/979/);
    expect(() => normalizeIsbn("123")).toThrow(/长度/);
    expect(() => normalizeIsbn("")).toThrow(/不能为空/);
  });
});

describe("validators", () => {
  it("validates known ISBNs", () => {
    for (const isbn of [
      "9780132350884",
      "9787115428028",
      "9787020002207",
      "9787544270878",
      "9780321125217",
    ]) {
      expect(isValidIsbn13(isbn)).toBe(true);
    }
    expect(isValidIsbn13("9780132350885")).toBe(false);
    expect(isValidIsbn10("0132350882")).toBe(true);
  });
});

describe("formatIsbn13", () => {
  it("formats a 13 digit ISBN", () => {
    expect(formatIsbn13("9787115428028")).toBe("978 7115 42802 8");
  });
});

describe("scanner add-on codes", () => {
  it("extracts the main ISBN from EAN-13 plus 5-digit add-on", () => {
    expect(normalizeIsbn("978711559602490000")).toBe("9787115596024");
    expect(normalizeIsbn("9787115596024 90000")).toBe("9787115596024");
    expect(normalizeIsbn("9787115596024 90000 12345")).toBe("9787115596024");
  });

  it("extracts an ISBN-10 embedded in a longer scanner payload", () => {
    expect(normalizeIsbn("ISBN 0132350882 90000")).toBe("9780132350884");
  });
});

describe("containsIsbn", () => {
  it("accepts ISBN barcodes and rejects QR URLs", () => {
    expect(containsIsbn("9787115596024")).toBe(true);
    expect(containsIsbn("978711559602490000")).toBe(true);
    expect(
      containsIsbn("http://weixin.qq.com/q/02t8ygI_BldwC10000M03C"),
    ).toBe(false);
  });
});
