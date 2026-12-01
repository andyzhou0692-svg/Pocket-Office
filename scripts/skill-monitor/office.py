"""Project the browser snapshot into compact, keyboard-selectable Pocket Office rows."""

from collections import defaultdict
from datetime import datetime
from zoneinfo import ZoneInfo

from activity import digest

PACIFIC = ZoneInfo("America/Los_Angeles")


def stamp(value):
    return datetime.fromtimestamp(value, PACIFIC).strftime("%b %d %H:%M") if value else "No receipt"


def row(label, summary, details):
    return {"label": label, "summary": summary, "details": details}


def project(snapshot):
    skills = {s["id"]: s for s in snapshot["skills"]}
    events = snapshot["events"]
    by_skill, by_chat, by_agent = defaultdict(list), defaultdict(list), defaultdict(list)
    for e in events:
        by_skill[e["skill"]].append(e)
        by_chat[e["harness"], e["chatId"]].append(e)
        by_agent[e["harness"], e["agent"]].append(e)

    def counts(records):
        direct = sum(e["kind"] != "automatic" for e in records)
        return f"{direct} direct · {len(records) - direct} auto"

    def skill_name(record):
        return skills.get(record["skill"], {}).get("name", record["skill"])

    def evidence(records):
        return [f"{stamp(e['at'])}   {e['kind']}   {skill_name(e)}\n{e['harness']} / {e['agent']} · {e['chat']}"
                for e in records]

    catalog = []
    for s in sorted(skills.values(), key=lambda s: (-sum(e["kind"] != "automatic" for e in by_skill[s["id"]]), s["name"].casefold(), s["id"])):
        records = by_skill[s["id"]]
        catalog.append(row(s["name"], counts(records), [s["trigger"], f"{s['source']} · {', '.join(s['harnesses']) or 'Reference only'}",
                            f"{len({(e['harness'], e['chatId']) for e in records})} chats", *evidence(records)]))
    conversations = [dict(row(records[0]["chat"], counts(records), [f"{harness} · {chat_id}", *evidence(records)]),
                          chatKey=digest(harness, chat_id))
                     for (harness, chat_id), records in by_chat.items()]
    agents = [row(f"{agent} · {harness}", counts(records), evidence(records))
              for (harness, agent), records in by_agent.items()]
    hooks = [row(h["name"], h["status"], [h["harness"] + " · " + h["event"], h.get("matcher") or "Every matching event",
            h["source"], h["detail"], f"Latest evidence in period: {stamp(h.get('lastSeen'))}",
            h.get("lastResult") or "No matched run result in this period."]) for h in snapshot["hooks"]]
    harnesses = [row(h["name"], h["status"], [h["detail"], h["activityDetail"], f"Latest observed activity: {stamp(h['lastSeen'])}"])
                 for h in snapshot["harnesses"]]
    direct = [e for e in events if e["kind"] != "automatic"]
    return {"period": snapshot["period"]["label"], "updated": stamp(snapshot["generatedAt"]),
            "summary": f"{len(skills)} in inventory   {len({e['skill'] for e in direct})} used   {len(direct)} direct loads   {len(events)-len(direct)} automatic",
            "groups": [dict(name=name, rows=rows) for name, rows in
                       (("Skills", catalog), ("Chats", conversations), ("Agents", agents), ("Harnesses", harnesses), ("Hooks", hooks))]}
