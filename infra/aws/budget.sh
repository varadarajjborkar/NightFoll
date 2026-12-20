#!/usr/bin/env bash
# Optional: create an AWS Budget for the project with email alerts at 50/80/100 percent. The address is an argument, never stored.
#   infra/aws/budget.sh you@example.com [usd]
source "$(dirname "$0")/common.sh"
EMAIL="${1:?email address for alerts}"; USD="${2:-$NF_BUDGET_USD}"
ACC="$(nf_account)"
notif() { echo "{\"Notification\":{\"NotificationType\":\"ACTUAL\",\"ComparisonOperator\":\"GREATER_THAN\",\"Threshold\":$1,\"ThresholdType\":\"PERCENTAGE\"},\"Subscribers\":[{\"SubscriptionType\":\"EMAIL\",\"Address\":\"$EMAIL\"}]}"; }
aws budgets create-budget --account-id "$ACC" --budget "{\"BudgetName\":\"nightfoll-ml\",\"BudgetLimit\":{\"Amount\":\"$USD\",\"Unit\":\"USD\"},\"TimeUnit\":\"MONTHLY\",\"BudgetType\":\"COST\",\"CostFilters\":{\"TagKeyValue\":[\"user:project\$nightfoll\"]}}" \
  --notifications-with-subscribers "$(notif 50)" "$(notif 80)" "$(notif 100)"
echo "budget created. Note: activate the project cost allocation tag in the Billing console for the tag filter to take effect."
