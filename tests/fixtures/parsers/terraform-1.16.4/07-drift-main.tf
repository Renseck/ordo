terraform {
  backend "local" {}
  required_providers {
    local = {
      source = "hashicorp/local"
    }
  }
}

resource "local_file" "drifted" {
  filename = "${path.module}/drifted.txt"
  content  = "fixture\n"
}
