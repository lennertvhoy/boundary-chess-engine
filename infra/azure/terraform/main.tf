# BoundaryChessEngine Azure research infrastructure
#
# This slice creates only a resource group. Compute resources are intentionally
# commented out; uncomment and adjust only when a batch experiment is approved
# and budgeted. No billable resources are provisioned by the current skeleton.

locals {
  required_tags = {
    project    = "BoundaryChessEngine"
    owner      = "Lennert"
    purpose    = "research-prototype"
    managed_by = "terraform"
    ttl        = "short"
  }
}

resource "azurerm_resource_group" "infinite_chess_research" {
  name     = var.resource_group_name
  location = var.location

  tags = local.required_tags
}

# Example: low-priority Spot VM for batch experiments.
# Uncomment only after estimating monthly cost and gaining explicit approval.
#
# resource "azurerm_virtual_machine" "batch_spot" {
#   name                  = "vm-boundarychessengine-batch-${var.environment}"
#   location              = azurerm_resource_group.infinite_chess_research.location
#   resource_group_name   = azurerm_resource_group.infinite_chess_research.name
#   vm_size               = "Standard_D2as_v5"
#   priority              = "Spot"
#   eviction_policy       = "Delete"
#
#   storage_os_disk {
#     name              = "osdisk-batch"
#     caching           = "ReadWrite"
#     create_option     = "FromImage"
#     managed_disk_type = "Standard_LRS"
#   }
#
#   os_profile {
#     computer_name  = "icbatch"
#     admin_username = "icadmin"
#   }
#
#   os_profile_linux_config {
#     disable_password_authentication = true
#     ssh_keys {
#       path     = "/home/icadmin/.ssh/authorized_keys"
#       key_data = "ssh-rsa PLACEHOLDER"
#     }
#   }
#
#   network_interface_ids = [azurerm_network_interface.batch.id]
#   tags                  = local.required_tags
# }
