import { describe, expect, test } from "bun:test"

import { textBody, truncateUtf8, utf8Size } from "../src/body"
import { Redactor } from "../src/redact"

const redactor = new Redactor()

describe("Redactor", () => {
  test("headers: fixed names and token-like names, names lower-cased", () => {
    expect(
      redactor.headers({
        "Authorization": "Bearer abc",
        "Cookie": "sid=1",
        "Set-Cookie": "sid=2",
        "X-Api-Key": "k",
        "X-Refresh-Token": "r",
        "X-Session-Id": "s",
        "Content-Type": "application/json",
      })
    ).toEqual({
      "authorization": "[redacted]",
      "cookie": "[redacted]",
      "set-cookie": "[redacted]",
      "x-api-key": "[redacted]",
      "x-refresh-token": "[redacted]",
      "x-session-id": "[redacted]",
      "content-type": "application/json",
    })
  })

  test("url: sensitive query params only, fragment kept", () => {
    expect(redactor.url("https://x.io/cb?access_token=abc&state=ok&code_verifier=1&pin=1234#frag")).toBe(
      "https://x.io/cb?access_token=[redacted]&state=ok&code_verifier=1&pin=[redacted]#frag"
    )
    expect(redactor.url("wss://ws.x.io/stream")).toBe("wss://ws.x.io/stream")
  })

  test("json: nested keys in any spelling, arrays, non-sensitive kept", () => {
    const input = {
      op: "auth",
      data: { "access_token": "bearer x", "refreshToken": "y", "Client-Secret": "z" },
      users: [{ name: "a", password: "p", otp: "123456", seed: "words" }],
      pinned: true,
      spinner: "on",
    }
    expect(redactor.json(input)).toEqual({
      op: "auth",
      data: { "access_token": "[redacted]", "refreshToken": "[redacted]", "Client-Secret": "[redacted]" },
      users: [{ name: "a", password: "[redacted]", otp: "[redacted]", seed: "[redacted]" }],
      pinned: true,
      spinner: "on",
    })
  })

  test("extra keys from options", () => {
    const custom = new Redactor(["walletAddress"])
    expect(custom.json({ wallet_address: "0xabc", amount: 1 })).toEqual({ wallet_address: "[redacted]", amount: 1 })
  })

  test("text: key-value pairs in broken JSON, form pairs and bearer tokens", () => {
    const text = '{"user":"a","access_token":"abc.def","nested":{"password": "p"}, "cut": "x'
    expect(redactor.text(text)).toBe(
      '{"user":"a","access_token":"[redacted]","nested":{"password": "[redacted]"}, "cut": "x'
    )
    expect(redactor.text("grant_type=refresh&refresh_token=zzz")).toBe("grant_type=refresh&refresh_token=[redacted]")
    expect(redactor.text("auth header Bearer eyJhbGciOi.payload.sig sent")).toBe("auth header Bearer [redacted] sent")
  })
})

describe("bodies", () => {
  test("utf8 size and truncation never split a character", () => {
    expect(utf8Size("aé€😀")).toBe(1 + 2 + 3 + 4)
    expect(truncateUtf8("aé€😀", 6)).toBe("aé€")
    expect(truncateUtf8("aé€😀", 5)).toBe("aé")
  })

  test("complete JSON is parsed and redacted", () => {
    const body = textBody('{"token":"t","id":1}', { maxBytes: 1000, redactor, contentType: "application/json" })
    expect(body).toEqual({
      size: 20,
      contentType: "application/json",
      kind: "json",
      json: { token: "[redacted]", id: 1 },
    })
  })

  test("JSON over the limit becomes redacted, truncated text", () => {
    const big = JSON.stringify({ access_token: "secret-value", filler: "x".repeat(100) })
    const body = textBody(big, { maxBytes: 60, redactor })
    expect(body.kind).toBe("text")
    if (body.kind !== "text") throw new Error("unreachable")
    expect(body.truncated).toBe(true)
    expect(body.size).toBe(utf8Size(big))
    expect(body.text).not.toContain("secret-value")
    expect(body.text).toContain('"access_token":"[redacted]"')
  })

  test("form bodies are redacted by key", () => {
    const body = textBody("username=a&password=b", {
      maxBytes: 1000,
      redactor,
      contentType: "application/x-www-form-urlencoded",
    })
    expect(body).toMatchObject({ kind: "text", text: "username=a&password=[redacted]", truncated: false })
  })
})
