def run(pages, fetch):
    stats = {"rows": 0}
    for page in pages:
        stats["rows"] += len(fetch(page))
    return stats["rows"]
