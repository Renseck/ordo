terraform {
  backend "local" {}
}

variable "secret" {
  type      = string
  sensitive = true
  default   = "DUMMY-VALUE-NOT-A-SECRET"
}

resource "terraform_data" "updated" {
  input = "v2"
}

resource "terraform_data" "replaced" {
  input            = "same"
  triggers_replace = "t2"
}

resource "terraform_data" "sensitive" {
  input = var.secret
}

import {
  to = terraform_data.imported
  id = "dummy-import-id"
}

resource "terraform_data" "imported" {
  input = "imported"
}

output "o" {
  value = terraform_data.updated.output
}
