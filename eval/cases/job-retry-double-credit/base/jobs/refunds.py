def handle(job, context):
    context.ledger.credit(job.account, job.cents)
    context.mailer.send_refund_notice(job.account, job.cents)
