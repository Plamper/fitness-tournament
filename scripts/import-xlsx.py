#!/usr/bin/env python3
"""
One-time importer converting `Fitness Tournament.xlsx` (Google Sheets export)
into an idempotent SQLite/D1 seed file (`data/seed.sql`).

Uses only Python standard library modules (zipfile, xml.etree.ElementTree, datetime, zoneinfo).
"""

from __future__ import annotations

import argparse
import datetime as dt
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from zoneinfo import ZoneInfo

NS = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
BERLIN_TZ = ZoneInfo("Europe/Berlin")
UTC_TZ = dt.timezone.utc
EXCEL_EPOCH = dt.datetime(1899, 12, 30, tzinfo=UTC_TZ)

CORE_EXERCISES = [
    "Push-ups",
    "Dips",
    "Pike Push-ups",
    "Pull-ups",
    "Chin-ups",
    "Squats",
    "Knee Raises",
    "Hang (sec)",
]


def sql_str(val: str | None) -> str:
    if val is None:
        return "NULL"
    return "'" + val.replace("'", "''") + "'"


def excel_serial_to_dt(serial: float) -> dt.datetime:
    # Treat Google Sheets serial timestamps as Europe/Berlin local wall time if integer/fractional,
    # and convert cleanly to UTC ISO-8601 + Europe/Berlin tournament_date.
    local_naive = dt.datetime(1899, 12, 30) + dt.timedelta(days=serial)
    local_aware = local_naive.replace(tzinfo=BERLIN_TZ)
    return local_aware.astimezone(UTC_TZ)


def excel_serial_to_iso_and_date(serial: float) -> tuple[str, str]:
    utc_dt = excel_serial_to_dt(serial)
    berlin_date = utc_dt.astimezone(BERLIN_TZ).strftime("%Y-%m-%d")
    return utc_dt.strftime("%Y-%m-%dT%H:%M:%SZ"), berlin_date


def excel_serial_to_ymd(serial: float) -> str:
    d = dt.date(1899, 12, 30) + dt.timedelta(days=int(round(serial)))
    return d.strftime("%Y-%m-%d")


def col_from_ref(ref: str) -> str:
    m = re.match(r"^([A-Z]+)\d+$", ref)
    return m.group(1) if m else ""


def load_shared_strings(zf: zipfile.ZipFile) -> list[str]:
    root = ET.fromstring(zf.read("xl/sharedStrings.xml"))
    strings: list[str] = []
    for si in root.findall("m:si", NS):
        parts = [t.text or "" for t in si.findall(".//m:t", NS)]
        strings.append("".join(parts))
    return strings


def read_sheet_rows(
    zf: zipfile.ZipFile, sheet_path: str, shared: list[str]
) -> dict[int, dict[str, str]]:
    root = ET.fromstring(zf.read(sheet_path))
    rows: dict[int, dict[str, str]] = {}
    for row_el in root.findall(".//m:sheetData/m:row", NS):
        rnum = int(row_el.attrib["r"])
        cells: dict[str, str] = {}
        for c_el in row_el.findall("m:c", NS):
            ref = c_el.attrib.get("r", "")
            col = col_from_ref(ref)
            ctype = c_el.attrib.get("t", "")
            v_el = c_el.find("m:v", NS)
            is_el = c_el.find("m:is", NS)
            val = ""
            if ctype == "s" and v_el is not None and v_el.text is not None:
                idx = int(v_el.text)
                val = shared[idx] if 0 <= idx < len(shared) else ""
            elif is_el is not None:
                val = "".join(t.text or "" for t in is_el.findall(".//m:t", NS))
            elif v_el is not None and v_el.text is not None:
                val = v_el.text
            if val != "":
                cells[col] = val
        if cells:
            rows[rnum] = cells
    return rows


def workbook_sheet_map(zf: zipfile.ZipFile) -> dict[str, str]:
    wb = ET.fromstring(zf.read("xl/workbook.xml"))
    rels = ET.fromstring(zf.read("xl/_rels/workbook.xml.rels"))
    rel_map: dict[str, str] = {}
    for rel in rels:
        rid = rel.attrib["Id"]
        target = rel.attrib["Target"]
        if not target.startswith("xl/"):
            target = "xl/" + target.lstrip("/")
        rel_map[rid] = target

    sheets: dict[str, str] = {}
    r_ns = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    for s in wb.findall(".//m:sheets/m:sheet", NS):
        name = s.attrib["name"]
        rid = s.attrib[r_ns]
        sheets[name] = rel_map[rid]
    return sheets


def is_float(s: str) -> bool:
    try:
        float(s)
        return True
    except ValueError:
        return False


def format_hof_result(title: str, raw: str | None) -> str:
    if not raw:
        return ""
    if title == "Half Marathon" and is_float(raw):
        total_seconds = int(round(float(raw) * 86400))
        h = total_seconds // 3600
        m = (total_seconds % 3600) // 60
        s = total_seconds % 60
        return f"{h:02d}:{m:02d}:{s:02d}"
    if is_float(raw):
        f = float(raw)
        if abs(f - round(f)) < 1e-9:
            return str(int(round(f)))
        return f"{f:g}"
    return raw


def parse_xlsx(xlsx_path: Path) -> tuple[str, dict[str, int]]:
    with zipfile.ZipFile(xlsx_path) as zf:
        shared = load_shared_strings(zf)
        sheets = workbook_sheet_map(zf)

        profiles_rows = read_sheet_rows(zf, sheets["Profiles"], shared)
        settings_rows = read_sheet_rows(zf, sheets["Settings"], shared)
        quests_rows = read_sheet_rows(zf, sheets["Quests"], shared)
        logs_rows = read_sheet_rows(zf, sheets["Logs"], shared)
        max_log_rows = read_sheet_rows(zf, sheets["Max Log"], shared)
        hof_rows = read_sheet_rows(zf, sheets["Hall of Fame"], shared)

    # 1. Parse Athletes + Core Maxes from Profiles
    header = profiles_rows[1]
    col_to_ex = {
        col: name for col, name in header.items() if name in CORE_EXERCISES
    }
    athletes: list[dict] = []
    athlete_id_by_name: dict[str, int] = {}
    for rnum in sorted(profiles_rows):
        if rnum == 1:
            continue
        row = profiles_rows[rnum]
        name = row.get("A", "").strip()
        if not name:
            continue
        aid = len(athletes) + 1
        athlete_id_by_name[name] = aid
        maxes = {}
        for col, ex in col_to_ex.items():
            raw = row.get(col)
            if raw is not None and is_float(raw):
                val = float(raw)
                maxes[ex] = None if val < 0 else val
            else:
                maxes[ex] = None
        athletes.append(
            {
                "id": aid,
                "name": name,
                "wins": int(round(float(row.get("B", "0")))),
                "daily_goals_met": int(round(float(row.get("C", "0")))),
                "current_streak": int(round(float(row.get("D", "0")))),
                "maxes": maxes,
            }
        )

    # 2. Parse Quests from Settings (rows 74..81)
    quests: list[dict] = []
    for idx, rnum in enumerate(range(74, 82)):
        row = settings_rows.get(rnum, {})
        if "D" in row:
            qname = row["D"].strip()
            quests.append(
                {
                    "name": qname,
                    "description": row.get("E", "").strip(),
                    "points": int(round(float(row.get("F", "0")))),
                    "guide_url": row.get("G", "").strip() or None,
                    "quest_type": "fixed",
                    "repeatable": 1 if "Repeatable" in qname else 0,
                    "sort_order": idx,
                }
            )
    for idx, rnum in enumerate(range(74, 82)):
        row = settings_rows.get(rnum, {})
        if "H" in row:
            qname = row["H"].strip()
            quests.append(
                {
                    "name": qname,
                    "description": row.get("I", "").strip(),
                    "points": int(round(float(row.get("J", "0")))),
                    "guide_url": row.get("K", "").strip() or None,
                    "quest_type": "variable",
                    "repeatable": 0,
                    "sort_order": idx,
                }
            )

    # 3. Parse Challenge Progress from Quests sheet (rows 11..18, cols K/L)
    challenge_prog: list[dict] = []
    for rnum in range(11, 20):
        row = quests_rows.get(rnum, {})
        pname = row.get("K", "").strip()
        if pname and pname in athlete_id_by_name:
            day = int(round(float(row.get("L", "0"))))
            challenge_prog.append(
                {
                    "athlete_id": athlete_id_by_name[pname],
                    "current_day": day,
                }
            )

    # 4. Parse Max Log (preserve chronological order, oldest -> newest)
    max_logs: list[dict] = []
    for rnum in sorted(max_log_rows):
        if rnum == 1:
            continue
        row = max_log_rows[rnum]
        name = row.get("B", "").strip()
        ex = row.get("C", "").strip()
        if not name or name not in athlete_id_by_name or not ex:
            continue
        ts = float(row["A"])
        iso_ts, _ = excel_serial_to_iso_and_date(ts)
        max_logs.append(
            {
                "athlete_id": athlete_id_by_name[name],
                "exercise": ex,
                "max_reps": float(row["D"]),
                "logged_at": iso_ts,
            }
        )

    # 5. Parse Activity Logs (Logs sheet has newest first; insert oldest first so IDs grow chronologically)
    activity_logs: list[dict] = []
    raw_log_rnums = [r for r in sorted(logs_rows, reverse=True) if r > 1]
    for rnum in raw_log_rnums:
        row = logs_rows[rnum]
        name = row.get("B", "").strip()
        item = row.get("C", "").strip()
        if not name or name not in athlete_id_by_name or not item:
            continue
        ts = float(row["A"])
        iso_ts, tdate = excel_serial_to_iso_and_date(ts)
        reps = float(row.get("D", "0"))

        if item.startswith("Quest:"):
            entry_type = "quest"
            item_name = item[len("Quest:") :].strip()
            modifiers = "Standard"
            added_load = 0.0
            eff_reps = reps
        elif item.startswith("Challenge:"):
            entry_type = "challenge"
            item_name = item[len("Challenge:") :].strip()
            modifiers = "Standard"
            added_load = 0.0
            eff_reps = reps
        else:
            entry_type = "exercise"
            item_name = item
            col_e = row.get("E", "")
            col_f = row.get("F", "")
            col_g = row.get("G", "")
            if col_g != "" and is_float(col_g):
                modifiers = col_e.strip() if col_e and not is_float(col_e) else "Standard"
                added_load = float(col_f) if col_f != "" and is_float(col_f) else 0.0
                eff_reps = float(col_g)
            elif col_e != "" and is_float(col_e):
                # Legacy rows before Modifiers/Added Load columns existed
                modifiers = "Standard"
                added_load = 0.0
                eff_reps = float(col_e)
            else:
                modifiers = col_e.strip() if col_e else "Standard"
                added_load = float(col_f) if col_f != "" and is_float(col_f) else 0.0
                eff_reps = reps

        activity_logs.append(
            {
                "logged_at": iso_ts,
                "tournament_date": tdate,
                "athlete_id": athlete_id_by_name[name],
                "entry_type": entry_type,
                "item_name": item_name,
                "reps": reps,
                "modifiers": modifiers,
                "added_load_pct": added_load,
                "effective_reps": eff_reps,
            }
        )

    # Track last logged date for Burpees challenge participants
    burpees_last_date: dict[int, str] = {}
    for entry in activity_logs:
        if entry["entry_type"] == "challenge":
            burpees_last_date[entry["athlete_id"]] = entry["tournament_date"]

    # 6. Parse Hall of Fame (rows >= 8; cols B..E = challenges, cols G..J = skills)
    hof_entries: list[dict] = []
    for rnum in sorted(hof_rows):
        if rnum < 8:
            continue
        row = hof_rows[rnum]
        if "B" in row and "C" in row and row["C"].strip() in athlete_id_by_name:
            title = row["B"].strip()
            hof_entries.append(
                {
                    "category": "challenge",
                    "title": title,
                    "athlete_id": athlete_id_by_name[row["C"].strip()],
                    "achieved_date": excel_serial_to_ymd(float(row["D"])),
                    "result_text": format_hof_result(title, row.get("E")),
                }
            )
        if "G" in row and "H" in row and row["H"].strip() in athlete_id_by_name:
            title = row["G"].strip()
            hof_entries.append(
                {
                    "category": "skill",
                    "title": title,
                    "athlete_id": athlete_id_by_name[row["H"].strip()],
                    "achieved_date": excel_serial_to_ymd(float(row["I"])),
                    "result_text": format_hof_result(title, row.get("J")),
                }
            )

    # Generate SQL statements
    now_iso = "2026-12-16T12:00:00Z"
    lines: list[str] = [
        "-- Generated by scripts/import-xlsx.py from Fitness Tournament.xlsx",
        "-- Apply once to empty DB after migrations/0001_init.sql",
        "DELETE FROM hall_of_fame_entries;",
        "DELETE FROM challenge_progress;",
        "DELETE FROM challenges;",
        "DELETE FROM quests;",
        "DELETE FROM activity_logs;",
        "DELETE FROM max_logs;",
        "DELETE FROM athlete_maxes;",
        "DELETE FROM daily_rollovers;",
        "DELETE FROM athletes;",
        "",
    ]

    for a in athletes:
        lines.append(
            f"INSERT INTO athletes (id, display_name, is_active, wins, daily_goals_met, current_streak, created_at) "
            f"VALUES ({a['id']}, {sql_str(a['name'])}, 1, {a['wins']}, {a['daily_goals_met']}, {a['current_streak']}, {sql_str(now_iso)});"
        )
        for ex in CORE_EXERCISES:
            val = a["maxes"].get(ex)
            val_sql = "NULL" if val is None else f"{val:g}"
            lines.append(
                f"INSERT INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) "
                f"VALUES ({a['id']}, {sql_str(ex)}, {val_sql}, {sql_str(now_iso)});"
            )

    lines.append("")
    for m in max_logs:
        lines.append(
            f"INSERT INTO max_logs (athlete_id, exercise, max_reps, logged_at) "
            f"VALUES ({m['athlete_id']}, {sql_str(m['exercise'])}, {m['max_reps']:g}, {sql_str(m['logged_at'])});"
        )

    lines.append("")
    for q in quests:
        lines.append(
            f"INSERT INTO quests (name, description, points, guide_url, quest_type, repeatable, sort_order, is_active) "
            f"VALUES ({sql_str(q['name'])}, {sql_str(q['description'])}, {q['points']}, {sql_str(q['guide_url'])}, "
            f"{sql_str(q['quest_type'])}, {q['repeatable']}, {q['sort_order']}, 1);"
        )

    lines.append("")
    lines.append(
        "INSERT INTO challenges (id, slug, name, description, is_active) VALUES "
        "(1, '100-days-of-burpees', '100 Days of Burpees', "
        "'Do the number of burpees for the day you are on (Day 1 = 1 rep, Day 100 = 100 reps). Each rep can also be logged separately as a push-up and explosive squat.', 1);"
    )
    for cp in challenge_prog:
        last_d = burpees_last_date.get(cp["athlete_id"])
        lines.append(
            f"INSERT INTO challenge_progress (challenge_id, athlete_id, current_day, last_logged_date) "
            f"VALUES (1, {cp['athlete_id']}, {cp['current_day']}, {sql_str(last_d)});"
        )

    lines.append("")
    for h in hof_entries:
        lines.append(
            f"INSERT INTO hall_of_fame_entries (category, title, athlete_id, achieved_date, result_text, created_at) "
            f"VALUES ({sql_str(h['category'])}, {sql_str(h['title'])}, {h['athlete_id']}, "
            f"{sql_str(h['achieved_date'])}, {sql_str(h['result_text'])}, {sql_str(now_iso)});"
        )

    lines.append("")
    # Batch activity_logs into multi-row INSERTs of 200 rows for fast D1 execution
    batch_size = 200
    for i in range(0, len(activity_logs), batch_size):
        chunk = activity_logs[i : i + batch_size]
        values_sql = ",\n  ".join(
            f"({sql_str(e['logged_at'])}, {sql_str(e['tournament_date'])}, {e['athlete_id']}, "
            f"{sql_str(e['entry_type'])}, {sql_str(e['item_name'])}, {e['reps']:.10g}, "
            f"{sql_str(e['modifiers'])}, {e['added_load_pct']:.10g}, {e['effective_reps']:.10g})"
            for e in chunk
        )
        lines.append(
            "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps) VALUES\n  "
            + values_sql
            + ";"
        )

    # Cutover watermark so 2026-12-16 remains live and rolls over on the next midnight boundary
    lines.append("")
    lines.append(
        "INSERT INTO daily_rollovers (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at) "
        f"VALUES ('2026-12-15', '[]', 0, '{{\"imported\": true}}', {sql_str(now_iso)});"
    )

    counts = {
        "athletes": len(athletes),
        "activity_logs": len(activity_logs),
        "max_logs": len(max_logs),
        "quests": len(quests),
        "hall_of_fame_entries": len(hof_entries),
        "challenge_progress": len(challenge_prog),
    }
    return "\n".join(lines) + "\n", counts


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", default="Fitness Tournament.xlsx")
    parser.add_argument("--output", default="data/seed.sql")
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()

    sql_text, counts = parse_xlsx(Path(args.input))
    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(sql_text, encoding="utf-8")

    print(f"Wrote {out_path} ({len(sql_text)} bytes): {counts}")
    if args.verify:
        expected = {
            "athletes": 11,
            "activity_logs": 4529,
            "max_logs": 208,
            "quests": 16,
            "hall_of_fame_entries": 17,
        }
        for k, v in expected.items():
            if counts[k] != v:
                print(f"VERIFICATION FAILED for {k}: got {counts[k]}, expected {v}", file=sys.stderr)
                return 1
        print("Verification passed: all expected record counts matched.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
