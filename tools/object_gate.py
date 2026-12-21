"""Require exact outcomes for each frozen Script in the integration suites."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

import object_cases
import call_cases
import array_cases
import intrinsic_cases
import control_cases
import selection_cases
import loop_cases
import register_cases
import guard_cases
import forward_cases
import naming_cases
import leaf_cases
import integrity_cases
import array_text_cases
import enumeration_cases
import iteration_cases
import pattern_cases
import assignment_cases
import parameter_cases
import class_cases
import heritage_cases
import field_cases
import private_cases
import identifier_cases
import short_circuit_cases
import generator_cases
import array_creation_cases
import array_search_cases
import array_copy_cases
import array_movement_cases
import reflect_call_cases
import proxy_cases
import joint_iteration_cases
import template_cases
import element_cases
import view_access_cases
import function_text_cases
import property_access_cases
import nested_proxy_cases
import home_cases
import prefix_cases
import visit_cases
import fold_cases
import symbol_cases
import indexed_cases
import movement_cases
import binary_cases
import math_cases
import bigint_cases
import string_cases
import wrapper_cases
import bound_cases
import descriptor_cases


CORPUS = "b266af54d8ba3824f34950b61b30868bd93b0c2a00c131c1c92e557fd488d09a"
SUITES = {
    "identifiers": (identifier_cases, "7acb02b3e300172d5d8038cfb4a676fd0e77030e310028e2bdcc07f98afb6920"),
    "short-circuit": (short_circuit_cases, "8bab47b9cc7b7970c3acf43afce7624c57aa2777e489a115b512817c66422e61"),
    "generators": (generator_cases, "436a2b1262d9ed8c028182d736f11e3409b4e3c1b0a68f48209c1317fda765f8"),
    "array-creation": (array_creation_cases, "3e3192c2122bed77c9c6e1088c16d6de5cd0edeae55e082ed04826a559b3ed1e"),
    "view-access": (view_access_cases, "af1df44353ea9f3ae3f1c7f24cc8ea80a135590d09f1209903418d3198e5f803"),
    "function-text": (function_text_cases, "7820be384d92eb7283b977a7c53f38b7bbfdd634b964cbc0657ae26857330a36"),
    "property-access": (property_access_cases, "da7753497dcd89cb78dc695e91efddfb1d4c62c2fca0ebaf3fb66123ab377910"),
    "elements": (element_cases, "7643b09d753be3727116607adbb5aab21f7abaf10d2fad801a87abc1bf6c8075"),
    "templates": (template_cases, "f976e269bf4ed20cbfd9809897e8a8caea02cf5cb61e70ad127c8912f178e7f5"),
    "joint-iteration": (joint_iteration_cases, "e29568f5b6aa9e85801e6bb4e359beb44283cf59767f1e67c2a5ec0ac43fcf9e"),
    "nested-proxy": (nested_proxy_cases, "b33f03bdce7b6438587df06519c444d4a8e050a9e9946822bbb1b4913bf6c3d8"),
    "proxy": (proxy_cases, "264ac99e73ad168367ea2f128cdbd82d6a8bf18e315447aeda5fa142e3972d4a"),
    "reflect-calls": (reflect_call_cases, "085a62b0e94aac6c4a73fb489aef17f0e953df291170dc4beb4a9ec2cfb6edac"),
    "array-movement": (array_movement_cases, "9e81c2ac407a17dd60feb3c38298af282dacadf6f7c041ee88dd3db1209d866d"),
    "array-copy": (array_copy_cases, "e7bf235a3fa3fc19f9d399a5339ac794c760be8a60752326baa15f95475e6278"),
    "array-search": (array_search_cases, "ca3951ad347a76fd3258acae74199d254c1a3057b1df48394064473d834a2748"),
    "private": (private_cases, "d7fc7c895497940102d592b74591ec684231283a4b3dd3e02c599f4c56449fba"),
    "fields": (field_cases, "edbea1d88b6b0adbe16aa26976007a479c44300d958774c7694c1c2d87b58b5c"),
    "home": (home_cases, "a7f12f18e16008fcde2692d6e72aec1d998b333f0799d4db9453db81d23dbc29"),
    "heritage": (heritage_cases, "11fb929d06dda192cfe5e903b568235705d796e32a31e14913525c3829e66d33"),
    "classes": (class_cases, "231e73f1049d604d2783404e396ed3f00bedc1b65588ad56727b0e7666492652"),
    "prefix": (prefix_cases, "bf21efd9aaa76b18eadc35356c2268aa1044372240f3b88bcc1909d709518973"),
    "parameters": (parameter_cases, "d38562965fb7f1ec1cea66cf4fd0a03a7de9094d18ad5176233e6408ec543313"),
    "assignments": (assignment_cases, "fce06414897e3d8a115ce82c8282a12d42ed46e62a2627d6fb89f4188eabc400"),
    "patterns": (pattern_cases, "d4d23a4d4fab3b7beaacbe801dc70a53d4f3e75f576bafa2cec6b77302919342"),
    "iteration": (iteration_cases, "5b1ebc6a6f7bb780b0214024892814e406939ba506939ecc449e59379408feb9"),
    "symbols": (symbol_cases, "1333ed4f94cff7401b9684ade33708999f43ca7b778daf78da0ae81df4df20a5"),
    "fold": (fold_cases, "99899101396e1b5b210258114a7e96ba080fe5701a727e3a3c5e2d95de4c1101"),
    "visits": (visit_cases, "4b11db006353b55356698125f28f642b7cfef9bdce14a43e6d3491dcf7261982"),
    "movement": (movement_cases, "8eb7b33750840ec7665e79dd3e54c431b023ea78708a5deef079c84540639df3"),
    "indexed": (indexed_cases, "59d37a4b567de289e59845b23dcec55e3e2dce8404a9767aaa5c84cade3eb511"),
    "binary": (binary_cases, "d58ddfd58cee14b80ad5498cb60526794323067cfeb0a7ea0739b81a7887154e"),
    "math": (math_cases, "dfc0027ac1459326a53be08818c90b10833b0af49e0b354c1b9fa4d17b4ff163"),
    "enumeration": (enumeration_cases, "69d4c0f8acd85b0c6bee7b846a002c2c52788d802a9d0d724f0eda22bad3bf53"),
    "array-text": (array_text_cases, "90c4625c29d16f396b7ffedd82a4ebbed200f7c82cb6ca818250a57ccf020f6f"),
    "bigints": (bigint_cases, "555aeeac966d5cca5f9d34a12aa9cd66312ed308513d8ce0cce2b7b90a432ba5"),
    "strings": (string_cases, "3d3ccc929358bf68c1621d07eb4f1cf73b69be9bce21b3b282ddf224c8d0e134"),
    "wrappers": (wrapper_cases, "3ed2050b6c5d9bf083cc0f9d3fb8818a9dda2504a6fcc4fdde45fbfb33a5cee0"),
    "integrity": (integrity_cases, "0256edbe222c8c2248c45e7925af784887d803c0842d9b284df92c53fafaa3de"),
    "bound": (bound_cases, "7d4b75d8b48f4fedf9115b2b7e2320b49d02d3896170cc81ea8c7c5eaab2d870"),
    "leaf": (leaf_cases, "4284ebae23f5adb18ffe8ea618e14b1746e632b233798249d4d100b04805af32"),
    "descriptor": (descriptor_cases, "f2a63ccd85aac095c7f2ea723646e884328814ce0c7f9289d4ce71a940ede508"),
    "naming": (naming_cases, "448bb2ab1992859ec7faedb58281df99b5364ce191055d10e21b7d088ad19d6c"),
    "forward": (forward_cases, "59e443cc33cb3d6eb568a457bbf5f79d9d2a786c7a9b2fedf8b0eccbafc44b9c"),
    "guard": (guard_cases, "78c4c6eb6f147731dc702d92587dc298e4311e5825db277000e6f6ecec1dda1e"),
    "register": (register_cases, "6cd695f0beb7a1d980c5fabbc6e13e1c1c3a85d63bf153ed606328f54fced6ca"),
    "loop": (loop_cases, "cf232bcc9b99a4de1f5898722c58d77a3e35525cb1c9449694e835157e4c8bfe"),
    "selection": (selection_cases, "419b2d3f985bb4686691dd42090bb7b61dcb6fb8cf7a35c8ab586e982881e8b0"),
    "control": (control_cases, "3b8baab2ec7f42a87a01e68a5944a1050f4d5b012f98fc500f512b327187a161"),
    "object": (object_cases, CORPUS),
    "call": (call_cases, "f7ba5f2a5d73f8745dddd67c676df5e0d711f7cafc54ec40f13bb248a4aac184"),
    "array": (array_cases, "54194700f50675b4a7a27b6e0a4e79fa33b0af012c6d2b902e588dfe6d83b730"),
    "intrinsic": (intrinsic_cases, "c1c6f95f240824c7be84d2cb99577bb0c1c2b5a37e51a689408537aa5d65434f"),
}


def check(rows, suite="object"):
    module, digest = SUITES[suite]
    samples = module.corpus()
    if hashlib.sha256(json.dumps(samples).encode()).hexdigest() != digest:
        raise ValueError(f"review the changed {suite} corpus before updating its gate")
    if len(rows) != len(samples):
        raise ValueError("wrong number of observations")
    counts = Counter()
    for i, ((src, expected), row) in enumerate(zip(samples, rows)):
        if (row["source"], row["expected"], row["reference"]) != (src, expected, expected):
            raise ValueError(f"case {i} input or reference mismatch")
        actual = row["candidate"]
        if row["status"] == "match" and actual == expected:
            counts["match"] += 1
        else:
            raise ValueError(f"case {i} failed with {actual}")
    return counts


def matrix(root, binary):
    """Require complete fixed inputs and one candidate binary across all suites."""
    executable = hashlib.sha256(binary.read_bytes()).hexdigest()
    driver = hashlib.sha256(Path(__file__).with_name("bindings.py").read_bytes()).hexdigest()
    total = 0
    for name, (_, corpus) in SUITES.items():
        folder = root / name
        receipt = json.loads((folder / "summary.json").read_bytes())
        for key, expected in (("suite", name), ("corpus", corpus),
                              ("driver", driver), ("ruvex", executable)):
            if receipt.get(key) != expected:
                raise ValueError(f"{name}: inconsistent {key}")
        rows = [json.loads(row) for row in (folder / "cases.jsonl").read_bytes().splitlines()]
        counts = check(rows, name)
        if receipt.get("counts") != counts:
            raise ValueError(f"{name}: inconsistent counts")
        total += counts["match"]
    return dict(ruvex=executable, suites=len(SUITES), matches=total)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--suite", choices=SUITES, default="object")
    mode.add_argument("--matrix", type=Path, metavar="CLI", help="check all suite folders against one CLI")
    args = parser.parse_args()
    if args.matrix:
        print(json.dumps(matrix(args.results, args.matrix)))
        raise SystemExit(0)
    directory = args.results
    observations = (directory / "cases.jsonl").read_text(encoding="utf8").splitlines()
    print(json.dumps(check([json.loads(line) for line in observations], args.suite)))
