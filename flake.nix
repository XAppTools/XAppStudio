{
	inputs = {
		nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
		rust-overlay = {
			url = "github:oxalica/rust-overlay";
			inputs.nixpkgs.follows = "nixpkgs";
		};
	};

	outputs = {
		self,
		nixpkgs,
		rust-overlay,
		...
	}: let
		inherit (nixpkgs) lib;
		inherit (lib.attrsets) genAttrs;
		linuxSystems = [ "x86_64-linux" "aarch64-linux" ];
		overlays = [(import rust-overlay)];

		forAllSystems = fn:
			genAttrs linuxSystems (
				system:
					fn (
						import nixpkgs {
							inherit system overlays;
							config.allowUnfree = true;
						}
					)
			);
	in {
		devShells =
			forAllSystems (pkgs: {
					default =
						pkgs.mkShell {
							nativeBuildInputs = [ pkgs.pkg-config ];
							buildInputs = with pkgs; [
								nixd
								alejandra
								(rust-bin.stable.latest.default.override {
										extensions = ["rust-src" "rust-analyzer"];
									})
							];
						};
				});
	};
}
