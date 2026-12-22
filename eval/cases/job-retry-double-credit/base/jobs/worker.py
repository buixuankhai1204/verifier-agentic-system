from jobs.settings import MAX_ATTEMPTS


def run(job, handler, context):
    for attempt in range(1, MAX_ATTEMPTS + 1):
        try:
            return handler(job, context)
        except ConnectionError:
            if attempt == MAX_ATTEMPTS:
                raise
