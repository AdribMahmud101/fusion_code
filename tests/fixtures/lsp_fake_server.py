#!/usr/bin/env python3
"""Deterministic fake LSP server for fusion_code e2e tests.

Speaks real Content-Length-framed JSON-RPC over stdio (the same wire a real
language server uses), answering every request the fusion_code `lsp` tool can send
with canned, verifiable responses. Used by tests/e2e/lsp_session_flow.rs.

Response shapes follow the LSP spec closely enough that the client-side
formatter sees exactly what rust-analyzer would produce for the same request
types. Position-based responses echo the 0-based position the client sent, so
tests can assert the 1-based -> 0-based conversion end to end.
"""

import json
import os
import sys


def uri(path: str) -> str:
    return "file://" + os.path.abspath(path)


def read_message():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        key, _, value = line.decode("ascii").partition(":")
        headers[key.strip().lower()] = value.strip()
    length = int(headers.get("content-length", "0"))
    if length == 0:
        return None
    return json.loads(sys.stdin.buffer.read(length).decode("utf-8"))


def write_message(msg):
    body = json.dumps(msg).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode("ascii"))
    sys.stdout.buffer.write(body)
    sys.stdout.buffer.flush()


def location(path: str, line: int, character: int) -> dict:
    return {
        "uri": uri(path),
        "range": {
            "start": {"line": line, "character": character},
            "end": {"line": line, "character": character + 1},
        },
    }


def call_item(name: str, path: str) -> dict:
    return {
        "name": name,
        "kind": 12,
        "uri": uri(path),
        "range": {
            "start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 1},
        },
        "selectionRange": {
            "start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 1},
        },
    }


def handle_request(message):
    method = message["method"]
    params = message.get("params") or {}
    result = None

    if method == "initialize":
        result = {
            "capabilities": {
                "positionEncoding": "utf-8",
                "textDocumentSync": 1,
                "definitionProvider": True,
                "referencesProvider": True,
                "hoverProvider": True,
                "documentSymbolProvider": True,
                "workspaceSymbolProvider": True,
                "implementationProvider": True,
                "callHierarchyProvider": True,
                "diagnosticProvider": {
                    "interFileDependencies": False,
                    "workspaceDiagnostics": False,
                },
            },
            "serverInfo": {"name": "fusion-code-fake-lsp", "version": "0.0.1"},
        }
    elif method == "shutdown":
        result = None
    elif method == "textDocument/definition":
        pos = params["position"]
        result = location("src/target.rs", pos["line"], pos["character"])
    elif method == "textDocument/implementation":
        pos = params["position"]
        result = location("src/impl.rs", pos["line"], pos["character"])
    elif method == "textDocument/references":
        pos = params["position"]
        result = [
            location("src/main.rs", pos["line"], pos["character"]),
            location("src/other.rs", 4, 2),
        ]
    elif method == "textDocument/hover":
        pos = params["position"]
        result = {
            "contents": {
                "kind": "markdown",
                "value": f"fake hover at L{pos['line']}C{pos['character']}",
            }
        }
    elif method == "textDocument/documentSymbol":
        result = [
            {
                "name": "outer_symbol",
                "kind": 12,
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 9, "character": 0},
                },
                "selectionRange": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 0, "character": 9},
                },
                "children": [
                    {
                        "name": "inner_symbol",
                        "kind": 6,
                        "range": {
                            "start": {"line": 3, "character": 0},
                            "end": {"line": 3, "character": 9},
                        },
                        "selectionRange": {
                            "start": {"line": 3, "character": 0},
                            "end": {"line": 3, "character": 9},
                        },
                    }
                ],
            }
        ]
    elif method == "workspace/symbol":
        query = params.get("query", "")
        result = [
            {
                "name": f"fake_symbol_{query}",
                "kind": 12,
                "location": location("src/symbols.rs", 0, 0),
            }
        ]
    elif method == "textDocument/prepareCallHierarchy":
        result = [call_item("prepared_item", "src/main.rs")]
    elif method == "callHierarchy/incomingCalls":
        result = [
            {
                "from": call_item("caller_fn", "src/caller.rs"),
                "fromRanges": [
                    {
                        "start": {"line": 4, "character": 2},
                        "end": {"line": 4, "character": 8},
                    }
                ],
            }
        ]
    elif method == "callHierarchy/outgoingCalls":
        result = [
            {
                "to": call_item("callee_fn", "src/callee.rs"),
                "fromRanges": [
                    {
                        "start": {"line": 2, "character": 0},
                        "end": {"line": 2, "character": 4},
                    }
                ],
            }
        ]
    elif method == "textDocument/diagnostic":
        result = {
            "kind": "full",
            "resultId": "fake-diagnostics-1",
            "items": [
                {
                    "range": {
                        "start": {"line": 1, "character": 4},
                        "end": {"line": 1, "character": 10},
                    },
                    "severity": 1,
                    "message": "fake type mismatch",
                    "source": "fake-check",
                    "code": "E0001",
                }
            ],
        }
    else:
        raise RuntimeError(f"unexpected method {method}")

    write_message({"jsonrpc": "2.0", "id": message["id"], "result": result})


def main():
    while True:
        message = read_message()
        if message is None:
            return
        method = message.get("method", "")
        if "id" not in message:
            # Notification: lifecycle and document events need no reply.
            if method == "exit":
                return
            continue
        if method == "shutdown":
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})
            continue
        handle_request(message)


if __name__ == "__main__":
    main()