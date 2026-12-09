/**
 * ISBN 规范化与校验，规则与 crates/domain/src/isbn.rs 保持一致。
 * 只做纯字符串处理，不依赖 DOM / React。
 */

export class IsbnError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "IsbnError";
  }
}

export function cleanIsbn(raw: string): string {
  return raw.replace(/[^0-9Xx]/g, "").toUpperCase();
}

export function isValidIsbn10(raw: string): boolean {
  const value = cleanIsbn(raw);
  if (value.length !== 10) {
    return false;
  }
  let sum = 0;
  for (let index = 0; index < value.length; index += 1) {
    const char = value[index];
    if (char === undefined) {
      return false;
    }
    let digit: number;
    if (char >= "0" && char <= "9") {
      digit = Number(char);
    } else if (char === "X" && index === 9) {
      digit = 10;
    } else {
      return false;
    }
    sum += (10 - index) * digit;
  }
  return sum % 11 === 0;
}

export function isValidIsbn13(raw: string): boolean {
  const value = cleanIsbn(raw);
  if (value.length !== 13 || !/^\d{13}$/.test(value)) {
    return false;
  }
  if (!value.startsWith("978") && !value.startsWith("979")) {
    return false;
  }
  return value[12] === ean13CheckDigit(value.slice(0, 12));
}

function ean13CheckDigit(firstTwelve: string): string {
  let sum = 0;
  for (let index = 0; index < firstTwelve.length; index += 1) {
    const digit = Number(firstTwelve[index] ?? "0");
    sum += index % 2 === 0 ? digit : digit * 3;
  }
  return String((10 - (sum % 10)) % 10);
}

function findValidIsbn13(value: string): string | null {
  for (let index = 0; index + 13 <= value.length; index += 1) {
    const candidate = value.slice(index, index + 13);
    if (isValidIsbn13(candidate)) {
      return candidate;
    }
  }
  return null;
}

function findValidIsbn10(value: string): string | null {
  for (let index = 0; index + 10 <= value.length; index += 1) {
    const candidate = value.slice(index, index + 10);
    if (isValidIsbn10(candidate)) {
      return candidate;
    }
  }
  return null;
}

/** 把 ISBN-10 或 ISBN-13 转成 13 位 ISBN；非法时抛 IsbnError。 */
export function toIsbn13(raw: string): string {
  const value = cleanIsbn(raw);

  // 图书条码常见“EAN-13 + 5 位附加码”（价格码）或前后噪声。
  // 优先从扫描串中提取校验通过的 13 位主 ISBN，再尝试 10 位。
  if (value.length > 13) {
    const isbn13 = findValidIsbn13(value);
    if (isbn13) {
      return isbn13;
    }
    const isbn10 = findValidIsbn10(value);
    if (isbn10) {
      const core = `978${isbn10.slice(0, 9)}`;
      return `${core}${ean13CheckDigit(core)}`;
    }
    throw new IsbnError("ISBN 长度必须为 10 或 13 位数字");
  }

  if (value.length === 10) {
    if (!isValidIsbn10(value)) {
      throw new IsbnError("ISBN-10 校验位不正确");
    }
    const core = `978${value.slice(0, 9)}`;
    return `${core}${ean13CheckDigit(core)}`;
  }
  if (value.length === 13) {
    if (!value.startsWith("978") && !value.startsWith("979")) {
      throw new IsbnError("仅支持 978/979 开头的图书 ISBN");
    }
    if (!isValidIsbn13(value)) {
      throw new IsbnError("ISBN-13 校验位不正确");
    }
    return value;
  }
  if (value.length === 0) {
    throw new IsbnError("ISBN 不能为空");
  }
  throw new IsbnError("ISBN 长度必须为 10 或 13 位数字");
}

/** 扫描结果里是否包含可识别的主 ISBN（供 UI 判断条码类型）。 */
export function containsIsbn(raw: string): boolean {
  try {
    normalizeIsbn(raw);
    return true;
  } catch {
    return false;
  }
}

export const normalizeIsbn = toIsbn13;

/**
 * 展示用分组（3-4-5-1）。这不是 ISBN 注册组/出版者分组的语义切分，
 * 正确切分需要 ISBN 范围数据；当前版本只做可读性分隔。
 */
export function formatIsbn13(isbn13: string): string {
  if (!/^\d{13}$/.test(isbn13)) {
    return isbn13;
  }
  return `${isbn13.slice(0, 3)} ${isbn13.slice(3, 7)} ${isbn13.slice(7, 12)} ${isbn13.slice(12)}`;
}
