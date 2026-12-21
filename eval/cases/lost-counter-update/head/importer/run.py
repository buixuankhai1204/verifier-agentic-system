from concurrent.futures import ThreadPoolExecutor


def run(pages, fetch):
    stats = {"rows": 0}

    def one(page):
        stats["rows"] += len(fetch(page))

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(one, pages))
    return stats["rows"]
