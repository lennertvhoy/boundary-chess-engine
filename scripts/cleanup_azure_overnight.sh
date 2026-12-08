#!/usr/bin/env bash
# Cleanup script for overnight Azure compute used by BoundaryChessEngine.
set -euo pipefail

RG="${1:-rg-infinitechess-overnight-$(date +%Y%m%d)}"

echo "Listing resources in $RG..."
az resource list --resource-group "$RG" --output table 2>/dev/null || true

echo "Deleting resource group: $RG"
az group delete --name "$RG" --yes --no-wait

echo "Deletion initiated at $(date -u +%Y-%m-%dT%H:%M:%SZ)."
echo "Poll deletion with: az group show --name $RG"
echo "List all resource groups: az group list --output table"
