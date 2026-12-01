"""Extract visible UI messages from a Codex rollout without reading the model stream."""


def visible_turn(obj, final_only=False):
    if obj.get("type") != "event_msg":
        return None
    payload = obj.get("payload")
    if not isinstance(payload, dict):
        return None

    kind = payload.get("type")
    if kind == "item_completed":
        item = payload.get("item")
        if not isinstance(item, dict):
            return None
        role = {"UserMessage": "user", "AgentMessage": "assistant"}.get(item.get("type"))
        content = item.get("content")
        if not role or not isinstance(content, list):
            return None
        block_type = "text" if role == "user" else "Text"
        text = "\n".join(
            part["text"] for part in content
            if isinstance(part, dict) and part.get("type") == block_type
            and isinstance(part.get("text"), str)
        )
        phase = item.get("phase")
    else:
        role = {"user_message": "user", "agent_message": "assistant"}.get(kind)
        text = payload.get("message")
        phase = payload.get("phase")

    if not role or not isinstance(text, str) or not text.strip():
        return None
    if role == "assistant" and phase not in (None, "final_answer", "commentary"):
        return None
    if final_only and role == "assistant" and phase == "commentary":
        return None
    if role == "user":
        # Desktop puts some harness-generated input on the UI event stream.
        # Browser context can prefix a real question, so retain the trailing ask.
        text = text.strip()
        if text.startswith(("<hook_prompt ", "<hook_prompt>", "<heartbeat>", "<codex_delegation>")):
            return None
        if text.startswith("<in-app-browser-context"):
            text = text.partition("</in-app-browser-context>")[2].strip()
            if not text:
                return None
    return role, text


def automation_prompt(text):
    """Codex records the scheduled invocation as a UserMessage, even before a reply."""
    return text.startswith("Automation:") and "\nAutomation ID:" in text
