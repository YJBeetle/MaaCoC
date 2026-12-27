"""Publish only a complete, verified set of desktop installers from this workflow run."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from time import sleep


# Only retry reads after a successful write. One immediate check, then
# at most 31 seconds of backoff per stage.
VISIBILITY_DELAYS = (1, 2, 4, 8, 16)


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)


def sha256(path):
    with path.open("rb") as file:
        return "sha256:" + hashlib.file_digest(file, "sha256").hexdigest()


def installers(root):
    files = {}
    for platform, ext in [("macOS", "dmg"), ("Windows", "exe"), ("Linux", "deb"), ("Linux", "AppImage")]:
        matches = list((root / f"maacoc-{platform}").rglob(f"*.{ext}"))
        if len(matches) != 1 or not matches[0].is_file() or not matches[0].stat().st_size:
            raise ValueError(f"{platform} 需要且仅允许一个非空 .{ext} 安装包")
        files[matches[0]] = sha256(matches[0])
    manifest = root / "SHA256SUMS"
    manifest.write_text("".join(f"{digest[7:]}  {path.name}\n" for path, digest in files.items()), encoding="utf-8")
    files[manifest] = sha256(manifest)
    return files


def uploaded(assets):
    return {a["name"]: (a["size"], a.get("digest")) for a in assets if a["state"] == "uploaded"}


def publish(root, repo, tag, sha, run_id):
    files = installers(root)
    expected = {p.name: (p.stat().st_size, digest) for p, digest in files.items()}
    marker = f"<!-- MaaCoC release run {run_id} at {sha} -->"
    notes = Path(__file__).resolve().parents[1] / "releases" / f"{tag}.md"
    # Only load a single, version-specific file from the checked-out commit.
    body = (notes.read_text(encoding="utf-8").strip() + "\n\n" if notes.name == f"{tag}.md" and notes.is_file() else "") + marker
    api = f"repos/{repo}/releases"

    def verify_tag():
        if gh("api", f"repos/{repo}/commits/{tag}", "--jq", ".sha").strip() != sha:
            raise RuntimeError("标签已经变更，取消发布")

    def find_release():
        pages = json.loads(gh("api", "--paginate", "--slurp", f"{api}?per_page=100"))
        matches = [r for page in pages for r in page if r["tag_name"] == tag]
        if not matches:
            return None
        if len(matches) != 1 or not matches[0]["draft"] or (matches[0]["body"] or "").replace("\r\n", "\n").strip() != body:
            raise RuntimeError("已有公开版本或其他草稿，拒绝覆盖")
        names = [asset["name"] for asset in matches[0]["assets"]]
        if len(names) != len(set(names)) or any(name not in expected for name in names):
            raise RuntimeError("草稿中含有意外附件或重复附件")
        return matches[0]

    def wait_for_visibility(previous=None):
        reason = "未找到本次草稿"
        for delay in (0, *VISIBILITY_DELAYS):
            if delay:
                print(f"{reason}，{delay} 秒后重新查询", file=sys.stderr)
                sleep(delay)
            current = find_release()
            if current is None:
                reason = "未找到本次草稿"
                continue
            if previous is None:
                return current
            if current["id"] != previous["id"]:
                raise RuntimeError("草稿已变化")
            complete = uploaded(current["assets"])
            for name, (size, digest) in complete.items():
                wanted_size, wanted_digest = expected[name]
                if size != wanted_size or (digest is not None and digest != wanted_digest):
                    raise RuntimeError(f"附件大小或摘要不一致，保留草稿：{name}")
            if len(current["assets"]) == len(expected) and complete == expected:
                return current
            reason = "安装包或校验文件不完整"
        raise RuntimeError(f"{reason}，保留草稿以便重试")

    verify_tag()
    draft = find_release()
    if draft is None:
        gh("release", "create", tag, "--repo", repo, "--verify-tag", "--draft", "--title", tag,
           "--notes", body, *(["--prerelease"] if "-" in tag else []))
        draft = wait_for_visibility()

    # --clobber deletes the old attachment before uploading its replacement.
    # Preserve already verified files if a previous attempt was interrupted.
    complete = uploaded(draft["assets"])
    pending = [str(path) for path in files if complete.get(path.name) != expected[path.name]]
    if pending:
        gh("release", "upload", tag, "--repo", repo, "--clobber", *pending)
    wait_for_visibility(draft)
    verify_tag()
    gh("api", "--method", "PATCH", f"{api}/{draft['id']}", "-F", "draft=false")


if __name__ == "__main__":
    publish(Path(sys.argv[1]), os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_REF_NAME"],
            os.environ["GITHUB_SHA"], os.environ["GITHUB_RUN_ID"])
