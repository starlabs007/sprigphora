//! One short sample per fence language (from spike S-05), for the test
//! that each language gives colors.

/// `(registry name, code)`.
pub const SAMPLES: &[(&str, &str)] = &[
    // Bundled by gpui-component 0.12 (`tree-sitter-languages`).
    (
        "json",
        r##"{"name": "sprig", "n": 3, "ok": true, "x": null}"##,
    ),
    (
        "astro",
        "---\nconst title = \"Hi\";\n---\n<h1 class=\"t\">{title}</h1>\n",
    ),
    (
        "bash",
        "#!/bin/sh\nfor f in *.md; do\n  echo \"$f\" # file\ndone\n",
    ),
    (
        "c",
        "#include <stdio.h>\nint main(void) {\n  return printf(\"%d\\n\", 42);\n}\n",
    ),
    (
        "cmake",
        "cmake_minimum_required(VERSION 3.20)\nproject(demo C)\nset(SRC main.c)\nadd_executable(demo ${SRC})\n",
    ),
    (
        "csharp",
        "using System;\nclass A {\n  static void Main() { Console.WriteLine(\"hi\"); }\n}\n",
    ),
    (
        "cpp",
        "#include <vector>\ntemplate <typename T>\nT sum(const std::vector<T>& v) { return T{}; }\n",
    ),
    (
        "css",
        "body > p.note { color: #333; margin: 0 4px; }\n@media (max-width: 600px) { a { display: none } }\n",
    ),
    (
        "diff",
        "--- a/x.txt\n+++ b/x.txt\n@@ -1,2 +1,2 @@\n-old line\n+new line\n context\n",
    ),
    (
        "ejs",
        "<ul>\n<% items.forEach(function(i) { %>\n  <li><%= i.name %></li>\n<% }) %>\n</ul>\n",
    ),
    (
        "elixir",
        "defmodule Greeter do\n  def hello(name), do: \"Hello, #{name}\" # hi\nend\n",
    ),
    (
        "erb",
        "<% if @user %>\n  <p><%= @user.name %></p>\n<% end %>\n",
    ),
    (
        "go",
        "package main\n\nimport \"fmt\"\n\nfunc main() { fmt.Println(\"hi\", 42) }\n",
    ),
    (
        "html",
        "<!DOCTYPE html>\n<html><body class=\"x\"><p>Hi <b>there</b></p></body></html>\n",
    ),
    (
        "java",
        "public class A {\n  public static void main(String[] args) { System.out.println(\"hi\"); }\n}\n",
    ),
    (
        "javascript",
        "// add\nexport function add(a, b) {\n  const s = `${a}`;\n  return a + b + 1;\n}\n",
    ),
    (
        "kotlin",
        "fun main() {\n  val xs = listOf(1, 2, 3)\n  println(\"sum = ${xs.sum()}\")\n}\n",
    ),
    (
        "lua",
        "local function add(a, b)\n  return a + b -- sum\nend\nprint(add(1, 2))\n",
    ),
    (
        "make",
        "CC = cc\nall: main.o\n\t$(CC) -o app main.o\n.PHONY: all\n",
    ),
    ("markdown", "# Title\n\nSome *text* and `code`.\n\n- item\n"),
    (
        "php",
        "<?php\nfunction add(int $a, int $b): int {\n  return $a + $b; // sum\n}\necho add(1, 2);\n",
    ),
    (
        "proto",
        "syntax = \"proto3\";\npackage demo;\nmessage User {\n  string name = 1;\n  int32 id = 2;\n}\n",
    ),
    (
        "python",
        "import os\n\ndef add(a: int, b: int) -> int:\n    \"\"\"Sum.\"\"\"\n    return a + b  # x\n",
    ),
    (
        "ruby",
        "class Greeter\n  def hi(name)\n    puts \"Hi #{name}\" # x\n  end\nend\n",
    ),
    (
        "rust",
        "fn main() {\n    let x: u32 = 42; // answer\n    println!(\"{x}\");\n}\n",
    ),
    (
        "scala",
        "object Main {\n  def main(args: Array[String]): Unit = println(\"hi\")\n}\n",
    ),
    (
        "sql",
        "SELECT id, name FROM users WHERE age > 18 ORDER BY name; -- all\n",
    ),
    (
        "svelte",
        "<script>\n  let count = 0;\n</script>\n<button on:click={() => count++}>{count}</button>\n",
    ),
    (
        "swift",
        "import Foundation\nstruct P { let x: Int }\nfunc add(_ a: Int, _ b: Int) -> Int { return a + b }\nprint(\"hi\")\n",
    ),
    (
        "toml",
        "[package]\nname = \"sprig\"\nversion = \"0.1.0\" # x\n",
    ),
    (
        "tsx",
        "export const App = (p: { n: number }) => <div className=\"a\">{p.n}</div>;\n",
    ),
    (
        "typescript",
        "interface P { x: number }\nexport function f(p: P): string {\n  return `${p.x}`;\n}\n",
    ),
    ("yaml", "name: sprig\nitems:\n  - a: 1\n    b: true # x\n"),
    (
        "zig",
        "const std = @import(\"std\");\npub fn main() void {\n    std.debug.print(\"hi {}\\n\", .{42});\n}\n",
    ),
    // Registered by us.
    (
        "haskell",
        "module Main where\n\nmain :: IO ()\nmain = putStrLn \"hi\" -- x\n",
    ),
    (
        "r",
        "x <- c(1, 2, 3)\nf <- function(a) { mean(a) } # x\nprint(f(x))\n",
    ),
    (
        "objc",
        "#import <Foundation/Foundation.h>\n@interface A : NSObject\n- (void)hi;\n@end\nint main() { NSLog(@\"hi\"); return 0; }\n",
    ),
    (
        "dart",
        "void main() {\n  final xs = <int>[1, 2, 3];\n  print('sum ${xs.length}'); // x\n}\n",
    ),
    (
        "powershell",
        "$items = Get-ChildItem -Path . -Filter *.md\nforeach ($i in $items) { Write-Host $i.Name } # x\n",
    ),
    (
        "xml",
        "<?xml version=\"1.0\"?>\n<root a=\"1\"><!-- c --><item>text</item></root>\n",
    ),
    (
        "nix",
        "{ pkgs ? import <nixpkgs> {} }:\npkgs.mkShell { buildInputs = [ pkgs.rustc ]; } # x\n",
    ),
    (
        "dockerfile",
        "FROM rust:1.80 AS build\nWORKDIR /app\nCOPY . .\nRUN cargo build --release # x\n",
    ),
    ("ini", "; comment\n[core]\neditor = vim\nautocrlf = false\n"),
    (
        "scss",
        "$c: #333;\n.note { color: $c; &:hover { color: red; } }\n@mixin m($x) { margin: $x; }\n",
    ),
    (
        "erlang",
        "-module(hi).\n-export([hi/1]).\nhi(Name) -> io:format(\"Hi ~s~n\", [Name]). % x\n",
    ),
    (
        "elm",
        "module Main exposing (main)\nimport Html exposing (text)\nmain = text \"hi\" -- x\n",
    ),
];
