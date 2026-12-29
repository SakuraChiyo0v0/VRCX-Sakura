"""Maintain one existing VRCX NAS workspace. No writes to the photo tree."""
import argparse
import base64
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import time
import xml.etree.ElementTree as ET
import zlib

from photo_sync import MONTH, IMAGES, checked

SCHEMA = "vrcx_sakura_dataset"
SCAN = SCHEMA + ".nas_photo_scan"
PHOTOS = SCHEMA + ".nas_photo_metadata"
MAX_BATCH = 128


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def sql(query, write=False):
    mode = "READ WRITE" if write else "READ ONLY"
    result = subprocess.run([
        "docker", "exec", "-i", "-u", "postgres", "postgres", "sh", "-c",
        'exec psql -X -qAt -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d postgres'
    ], input=f"BEGIN {mode}; SET LOCAL statement_timeout='30s';\n{query}\nCOMMIT;",
        capture_output=True, encoding="utf8", timeout=55, check=True)
    return json.loads(result.stdout)


def literal(data):
    # psql must never see raw paths, world names, or other user-controlled data.
    token = base64.b64encode(json.dumps(data).encode()).decode()
    return f"convert_from(decode('{token}','base64'),'UTF8')::jsonb"


def as_id(s, prefix):
    if isinstance(s, str) and re.fullmatch(prefix + r"[a-fA-F0-9]{8}(?:-[a-fA-F0-9]{4}){3}-[a-fA-F0-9]{12}", s):
        return s


def captured(meta, name, fallback):
    try:
        stamp = dt.datetime.fromisoformat(str(meta.get("timestamp")))
        if stamp.tzinfo:
            return int(stamp.timestamp() * 1000)
    except (ValueError, OverflowError):
        pass
    match = re.search(r"VRChat_(?:\d+x\d+_)?(\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d\.\d{1,6})", name)
    if match:
        try:
            return int(dt.datetime.strptime(match[1], "%Y-%m-%d_%H-%M-%S.%f").timestamp() * 1000)
        except (ValueError, OverflowError):
            pass
    return fallback


def png(stream):
    if stream.read(8) != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Invalid PNG")
    meta, native = {}, {}
    width = height = None
    budget = 2 ** 20
    for _ in range(65536):
        length, tag = struct.unpack(">I4s", stream.read(8))
        if tag == b"IHDR" and length == 13:
            width, height = struct.unpack(">II", stream.read(13)[:8])
            if not (0 < width < 2**31 and 0 < height < 2**31):
                raise ValueError("Bad image dimensions")
        elif tag in (b"iTXt", b"tEXt") and length <= budget:
            budget -= length
            block = stream.read(length)
            if zlib.crc32(tag + block) != struct.unpack(">I", stream.read(4))[0]:
                continue
            try:
                key, data = block.split(b"\0", 1)
                if tag == b"iTXt":
                    if data[:2] != b"\0\0":
                        continue
                    data = data[2:].split(b"\0", 2)[2]
                if key == b"Description":
                    item = json.loads(data)
                    if isinstance(item, dict):
                        meta = item
                elif b"<x:xmpmeta" in data and b"<!DOCTYPE" not in data:
                    xml = ET.fromstring(data[data.index(b"<x:xmpmeta"):])
                    native = {el.tag.split("}")[-1]: el.text for el in xml.iter() if el.text}
            except (IndexError, ValueError, ET.ParseError, RecursionError):
                continue
            continue
        elif tag == b"IEND" and length == 0 and stream.read(4) == b"\xaeB\x60\x82":
            if native:
                author = meta.get("author") or {}
                if isinstance(author, dict):
                    author["id"] = native.get("AuthorID") or author.get("id") or native.get("Author")
                    meta["author"] = author
                meta["world"] = {"id": native.get("WorldID", "").split(":")[0],
                                 "name": native.get("WorldDisplayName")}
                meta["timestamp"] = native.get("DateTime")
            return width, height, meta
        else:
            stream.seek(length, 1)
        stream.seek(4, 1)
    raise ValueError("Excessive chunk count")


def record(path, info):
    width = height = None
    meta = {}
    status = "absent"
    if path.suffix.lower() == ".png":
        with os.fdopen(os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)), "rb") as stream:
            try:
                width, height, meta = png(stream)
            except (ValueError, struct.error):
                pass
        status = "parsed" if meta else "error"
    author, world, players = (meta.get(k) for k in ("author", "world", "players"))
    author = author if isinstance(author, dict) else {}
    world = world if isinstance(world, dict) else {}
    players = players if isinstance(players, list) else []
    ids = {as_id(p.get("id"), "usr_") for p in players if isinstance(p, dict)}
    name = world.get("name")
    modified = info.st_mtime_ns // 1000000
    row = dict(relative_path=f"{path.parent.name}/{path.name}", bytes=info.st_size,
               modified_ms=modified, captured_ms=captured(meta, path.name, modified),
               width=width, height=height, world_id=as_id(world.get("id"), "wrld_"),
               world_name=name.replace("\0", "").encode("utf8", "replace").decode() if isinstance(name, str) else None,
               author_id=as_id(author.get("id"), "usr_"), avatar_id=as_id(author.get("avatarId"), "avtr_"),
               player_ids=sorted(ids - {None}), inferred=meta.get("inferredFromHistory") is True,
               metadata_status=status)
    row["fingerprint"] = sha(json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(",", ":")))
    return row


def folders(root):
    checked(root, stat.S_ISDIR)
    months = {p.name: checked(p, stat.S_ISDIR).st_mtime_ns // 1000000
              for p in root.iterdir() if MONTH.fullmatch(p.name)}
    if not months:
        raise ValueError("No mounted photo library")
    return months


def collect(root, changed, versions, missing, verify=False):
    rows, seen = [], set()
    pending = False
    for month in sorted(changed, reverse=True):
        for path in (root / month).iterdir():
            if path.suffix.lower() not in IMAGES or re.search(r'[\\:*?"<>|\x00-\x1f]', path.name):
                continue
            rel = month + "/" + path.name
            seen.add(rel)
            # The uploader publishes immutable names. Avoid an inode read for
            # every historical photo on a busy HDD. Recheck reappearing files.
            if not verify and rel in versions and rel not in missing:
                continue
            info = checked(path, stat.S_ISREG)
            if versions.get(rel) == [info.st_size, info.st_mtime_ns // 1000000]:
                missing.discard(rel)
                continue
            if not info.st_size or time.time() - info.st_mtime < 15 or len(rows) >= MAX_BATCH:
                pending = True
                continue
            row = record(path, info)
            after = checked(path, stat.S_ISREG)
            if (info.st_size, info.st_mtime_ns) != (after.st_size, after.st_mtime_ns):
                pending = True
                continue
            rows.append(row)
            missing.discard(rel)
    if not pending:
        missing.update(set(versions) - seen)
    return rows, pending


def maintain(root, unc, apply, force=False, verify=False):
    source = sha(unc.lower())
    # Refuse unseeded or ambiguous mappings. Do not create workspaces.
    state = sql(f"""SELECT json_build_object('workspace',workspace, 'months',months,
        'missing',missing, 'checked',checked_at, 'full',full_at < now()-interval '1 hour')
        FROM {SCAN} WHERE source_id='{source}';""")
    workspace = state["workspace"]
    where = f"workspace=({literal(workspace)} #>> '{{}}') AND source_id='{source}'"
    months = folders(root)
    full = force or verify or state["full"]
    changed = [m for m in months if full or months[m] != state["months"].get(m)]
    if not changed and months == state["months"]:
        print("months=0 written=0")
        return
    versions = sql(f"""SELECT coalesce(json_object_agg(relative_path,json_build_array(bytes,modified_ms)),'{{}}')
        FROM {PHOTOS} WHERE {where} AND split_part(relative_path,'/',1)
        IN (SELECT jsonb_array_elements_text({literal(changed)}));""")
    missing = set(state["missing"])
    rows, pending = collect(root, changed, versions, missing, verify)
    if folders(root) != months:
        raise RuntimeError("Library changed during scan, retry next run")
    print(f"months={len(changed)} known={len(versions)} updates={len(rows)} missing={len(missing)} pending={pending}")
    if not apply:
        return
    # Recheck the snapshot under the same per-library lock as older clients.
    # Skip advancing the checkpoint until all files in this batch are stable.
    result = sql(f"""
        WITH locked AS MATERIALIZED (
          SELECT workspace,source_id FROM {SCAN}
          WHERE {where} AND checked_at=({literal(state["checked"])} #>> '{{}}')::timestamptz
          AND pg_try_advisory_xact_lock(hashtext(workspace),hashtext(source_id)) FOR UPDATE
        ), written AS (
          INSERT INTO {PHOTOS} AS old
          (workspace,source_id,relative_path,bytes,modified_ms,captured_ms,width,height,world_id,
           world_name,author_id,avatar_id,player_ids,inferred,metadata_status,fingerprint)
          SELECT locked.workspace,locked.source_id,r.relative_path,r.bytes,r.modified_ms,r.captured_ms,
            r.width,r.height,r.world_id,r.world_name,r.author_id,r.avatar_id,r.player_ids,r.inferred,
            r.metadata_status,r.fingerprint
          FROM locked CROSS JOIN jsonb_populate_recordset(NULL::{PHOTOS},{literal(rows)}) r
          ON CONFLICT(workspace,source_id,relative_path) DO UPDATE SET
            (bytes,modified_ms,captured_ms,width,height,world_id,world_name,author_id,avatar_id,
             player_ids,inferred,metadata_status,fingerprint,updated_at)=
            (excluded.bytes,excluded.modified_ms,excluded.captured_ms,excluded.width,excluded.height,
             excluded.world_id,excluded.world_name,excluded.author_id,excluded.avatar_id,
             excluded.player_ids,excluded.inferred,excluded.metadata_status,excluded.fingerprint,now())
          WHERE old.modified_ms < excluded.modified_ms OR
             (old.modified_ms=excluded.modified_ms AND old.bytes<>excluded.bytes)
          RETURNING 1
        ), checkpoint AS (
          UPDATE {SCAN} s SET checked_at=now(), months={literal(months)},
            full_at=CASE WHEN {full} THEN now() ELSE full_at END,
            changed_at=CASE WHEN missing<>{literal(sorted(missing))} THEN now() ELSE changed_at END,
            missing={literal(sorted(missing))}
          FROM locked l WHERE (s.workspace,s.source_id)=(l.workspace,l.source_id) AND NOT {pending}
          RETURNING 1
        ) SELECT json_build_object('locked',exists(select from locked),
          'written',(select count(*) from written),'checked',(select count(*) from checkpoint));""", True)
    print(result)
    if not result["locked"]:
        raise RuntimeError("Concurrent scan, retry next run")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("unc")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--verify", action="store_true", help="also stat existing files after in-place edits")
    args = parser.parse_args()
    maintain(args.root, args.unc, args.apply, args.full, args.verify)
